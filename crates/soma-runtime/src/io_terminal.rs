/*****************************************************************************
 * Copyright (c) 2007 Nicholas Marriott <nicm@users.sourceforge.net>
 *
 * Permission to use, copy, modify, and distribute this software for any
 * purpose with or without fee is hereby granted, provided that the above
 * copyright notice and this permission notice appear in all copies.
 *
 * THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
 * WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
 * MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
 * ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
 * WHATSOEVER RESULTING FROM LOSS OF MIND, USE, DATA OR PROFITS, WHETHER IN
 * AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
 * OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
 ****************************************************************************/

use std::io;

use crate::flow::write_protocol::IoFailure;

/// Shared read bound for stream transports and fused native endpoints.
///
/// # Examples
///
/// ```
/// use std::io::Read;
///
/// use soma_runtime::io_terminal::READ_QUANTUM;
///
/// let bytes = vec![b'x'; READ_QUANTUM + 3];
/// let mut input = bytes.as_slice();
/// let mut buffer = [0; READ_QUANTUM];
/// assert_eq!(buffer.len(), 16 * 1024);
/// assert_eq!(
///     input
///         .read(&mut buffer)
///         .unwrap(),
///     READ_QUANTUM
/// );
/// assert_eq!(input, b"xxx");
/// ```
pub const READ_QUANTUM: usize = 16 * 1024;

/// Why raw transport I/O stopped; distinct from a child's wait status and reaping state.
/// Failures preserve both the I/O category and optional OS code for the synchronous owner.
///
/// # Examples
///
/// ```
/// use std::io;
///
/// use soma_runtime::flow::write_protocol::IoFailure;
/// use soma_runtime::io_terminal::StreamTerminalCause;
///
/// let error = io::Error::new(io::ErrorKind::PermissionDenied, "read denied");
/// assert_eq!(
///     StreamTerminalCause::from_error(&error),
///     StreamTerminalCause::Failed(IoFailure::from_parts(io::ErrorKind::PermissionDenied, None))
/// );
/// assert_ne!(StreamTerminalCause::Eof, StreamTerminalCause::Cancelled);
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StreamTerminalCause {
    /// Input reached EOF, including a PTY master's `EIO` after the slave's last close.
    Eof,
    /// The transport stopped on an owner shutdown request or loss of its control route, not an I/O result.
    Cancelled,
    /// Transport I/O, admission, or event delivery failed with the attached error classification.
    Failed(IoFailure),
}

impl StreamTerminalCause {
    /// Captures failure kind and optional errno for owner dispatch without retaining the original I/O error.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::io;
    ///
    /// use soma_runtime::flow::write_protocol::IoFailure;
    /// use soma_runtime::io_terminal::StreamTerminalCause;
    ///
    /// let broken_pipe = io::Error::from_raw_os_error(32);
    /// assert_eq!(
    ///     StreamTerminalCause::from_error(&broken_pipe),
    ///     StreamTerminalCause::Failed(IoFailure::from_parts(io::ErrorKind::BrokenPipe, Some(32)))
    /// );
    /// ```
    pub fn from_error(error: &io::Error) -> Self {
        Self::Failed(IoFailure::from_error(error))
    }
}
