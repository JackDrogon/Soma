/*
 * Copyright (c) 2007, 2009 Nicholas Marriott <nicholas.marriott@gmail.com>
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
 */

//! The remaining calls: version, ready, resize, exit, detach, lock, suspend, exec and flags.

use crate::frame::MAX_PAYLOAD_LEN;
use crate::message_type::MessageType;
use crate::outgoing::Outgoing;
use crate::payload::{PayloadError, c_string, empty, exact, push_c_string};

/// `MSG_VERSION`: a protocol version mismatch, with no payload.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::lifecycle::Version;
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let message = Version.encode();
/// assert_eq!(message.message_type(), MessageType::MSG_VERSION);
/// assert_eq!(Version::decode(message.payload()), Ok(Version));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version;

impl Version {
    /// Encodes the empty `MSG_VERSION` payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Version;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let message = Version.encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_VERSION);
    /// assert_eq!(message.payload(), b"");
    /// ```
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(MessageType::MSG_VERSION, Vec::new())
    }

    /// Decodes `MSG_VERSION`, requiring an empty payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Version;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// assert_eq!(Version::decode(b""), Ok(Version));
    /// assert_eq!(Version::decode(b"\0"), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        empty(payload)?;
        Ok(Self)
    }
}

/// `MSG_DETACH` or `MSG_DETACHKILL`: detach from the named session.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::lifecycle::Detach;
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let detach = Detach {
///     kill: false,
///     session: b"work-\xff",
/// };
/// let message = detach.encode();
/// assert_eq!(message.message_type(), MessageType::MSG_DETACH);
/// assert_eq!(Detach::decode(message.message_type(), message.payload()), Ok(detach));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Detach<'a> {
    /// Whether to send `MSG_DETACHKILL` instead of `MSG_DETACH`.
    pub kill: bool,
    /// The `MSG_DETACH` or `MSG_DETACHKILL` session name, without its trailing NUL.
    pub session: &'a [u8],
}

impl<'a> Detach<'a> {
    /// Encodes `MSG_DETACH` or `MSG_DETACHKILL`, appending one NUL to the session name.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Detach;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let message = Detach {
    ///     kill: true,
    ///     session: b"work",
    /// }
    /// .encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_DETACHKILL);
    /// assert_eq!(message.payload(), b"work\0");
    /// ```
    pub fn encode(&self) -> Outgoing {
        let kind = if self.kill {
            MessageType::MSG_DETACHKILL
        } else {
            MessageType::MSG_DETACH
        };
        let mut payload = Vec::new();
        push_c_string(&mut payload, self.session);
        Outgoing::new(kind, payload)
    }

    /// Decodes `MSG_DETACH` or `MSG_DETACHKILL`; callers must pass one of these two types.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Detach;
    /// use soma_tmux_ipc::message_type::MessageType;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// let expected = Detach {
    ///     kill: true,
    ///     session: b"work",
    /// };
    /// assert_eq!(Detach::decode(MessageType::MSG_DETACHKILL, b"work\0"), Ok(expected));
    /// assert_eq!(Detach::decode(MessageType::MSG_DETACH, b"work"), Err(PayloadError::String));
    /// ```
    pub fn decode(kind: MessageType, payload: &'a [u8]) -> Result<Self, PayloadError> {
        Ok(Self {
            kill: kind == MessageType::MSG_DETACHKILL,
            session: c_string(payload)?,
        })
    }
}

/// `MSG_EXIT`: an exit status and optional message.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::lifecycle::Exit;
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let exit = Exit {
///     status: 7,
///     message: Some(b"done"),
/// };
/// let message = exit.encode();
/// assert_eq!(message.message_type(), MessageType::MSG_EXIT);
/// let update = Exit::decode(message.payload()).unwrap();
/// assert_eq!(update.status, Some(exit.status));
/// assert_eq!(update.message, exit.message);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exit<'a> {
    /// The `MSG_EXIT` native-endian exit status.
    pub status: i32,
    /// The optional `MSG_EXIT` message, without its trailing NUL.
    pub message: Option<&'a [u8]>,
}

impl<'a> Exit<'a> {
    /// Encodes `MSG_EXIT`, appending one NUL only when a message is present.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Exit;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let message = Exit {
    ///     status: 7,
    ///     message: Some(b"done"),
    /// }
    /// .encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_EXIT);
    /// assert_eq!(message.payload(), [&7_i32.to_ne_bytes()[..], b"done\0"].concat());
    /// ```
    pub fn encode(&self) -> Outgoing {
        let mut payload = self
            .status
            .to_ne_bytes()
            .to_vec();
        if let Some(message) = self.message {
            push_c_string(&mut payload, message);
        }
        Outgoing::new(MessageType::MSG_EXIT, payload)
    }

    /// Decodes `MSG_EXIT` updates, preserving absent values and discarding the message's final byte.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Exit;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// let payload = [&7_i32.to_ne_bytes()[..], b"done!"].concat();
    /// let update = Exit::decode(&payload).unwrap();
    /// assert_eq!(update.status, Some(7));
    /// assert_eq!(update.message, Some(&b"done"[..]));
    /// assert_eq!(Exit::decode(&[0; 3]), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &'a [u8]) -> Result<ExitUpdate<'a>, PayloadError> {
        if payload.is_empty() {
            return Ok(ExitUpdate {
                status: None,
                message: None,
            });
        }
        let (status, tail) = payload
            .split_at_checked(4)
            .ok_or(PayloadError::Size)?;
        let status = Some(i32::from_ne_bytes(exact::<4>(status)?));
        let message = if tail.is_empty() {
            None
        } else {
            // Upstream overwrites the final byte with NUL rather than requiring a terminator.
            let bytes = &tail[..tail.len() - 1];
            let end = bytes
                .iter()
                .position(|byte| *byte == 0)
                .unwrap_or(bytes.len());
            Some(&bytes[..end])
        };
        Ok(ExitUpdate {
            status,
            message,
        })
    }
}

/// `MSG_EXIT`: decoded updates, where absent fields preserve the endpoint's existing values.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::lifecycle::{Exit, ExitUpdate};
///
/// assert_eq!(
///     Exit::decode(b""),
///     Ok(ExitUpdate {
///         status: None,
///         message: None
///     })
/// );
/// let message = Exit {
///     status: 7,
///     message: None,
/// }
/// .encode();
/// assert_eq!(
///     Exit::decode(message.payload()),
///     Ok(ExitUpdate {
///         status: Some(7),
///         message: None
///     })
/// );
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExitUpdate<'a> {
    /// The `MSG_EXIT` status update, absent for an empty payload.
    pub status: Option<i32>,
    /// The `MSG_EXIT` message update, absent when no bytes follow the status.
    pub message: Option<&'a [u8]>,
}

/// `MSG_EXITED`: the server acknowledges the client's exit, with no payload.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::lifecycle::Exited;
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let message = Exited.encode();
/// assert_eq!(message.message_type(), MessageType::MSG_EXITED);
/// assert_eq!(Exited::decode(message.payload()), Ok(Exited));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exited;

impl Exited {
    /// Encodes the empty `MSG_EXITED` payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Exited;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let message = Exited.encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_EXITED);
    /// assert_eq!(message.payload(), b"");
    /// ```
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(MessageType::MSG_EXITED, Vec::new())
    }

    /// Decodes `MSG_EXITED`, requiring an empty payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Exited;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// assert_eq!(Exited::decode(b""), Ok(Exited));
    /// assert_eq!(Exited::decode(b"\0"), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        empty(payload)?;
        Ok(Self)
    }
}

/// `MSG_EXITING`: the client announces its exit, with no payload.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::lifecycle::Exiting;
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let message = Exiting.encode();
/// assert_eq!(message.message_type(), MessageType::MSG_EXITING);
/// assert_eq!(Exiting::decode(message.payload()), Ok(Exiting));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exiting;

impl Exiting {
    /// Encodes the empty `MSG_EXITING` payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Exiting;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let message = Exiting.encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_EXITING);
    /// assert_eq!(message.payload(), b"");
    /// ```
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(MessageType::MSG_EXITING, Vec::new())
    }

    /// Decodes `MSG_EXITING`, requiring an empty payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Exiting;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// assert_eq!(Exiting::decode(b""), Ok(Exiting));
    /// assert_eq!(Exiting::decode(b"\0"), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        empty(payload)?;
        Ok(Self)
    }
}

/// `MSG_LOCK`: the command the client should run to lock its terminal.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::lifecycle::Lock;
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let lock = Lock {
///     command: b"vlock",
/// };
/// let message = lock.encode();
/// assert_eq!(message.message_type(), MessageType::MSG_LOCK);
/// assert_eq!(Lock::decode(message.payload()), Ok(lock));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lock<'a> {
    /// The `MSG_LOCK` command, without its trailing NUL.
    pub command: &'a [u8],
}

impl<'a> Lock<'a> {
    /// Encodes `MSG_LOCK`, appending one NUL to the command.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Lock;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let message = Lock {
    ///     command: b"vlock",
    /// }
    /// .encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_LOCK);
    /// assert_eq!(message.payload(), b"vlock\0");
    /// ```
    pub fn encode(&self) -> Outgoing {
        let mut payload = Vec::new();
        push_c_string(&mut payload, self.command);
        Outgoing::new(MessageType::MSG_LOCK, payload)
    }

    /// Decodes `MSG_LOCK`, requiring a non-empty, NUL-terminated payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Lock;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// let expected = Lock {
    ///     command: b"vlock",
    /// };
    /// assert_eq!(Lock::decode(b"vlock\0"), Ok(expected));
    /// assert_eq!(Lock::decode(b"vlock"), Err(PayloadError::String));
    /// ```
    pub fn decode(payload: &'a [u8]) -> Result<Self, PayloadError> {
        Ok(Self {
            command: c_string(payload)?,
        })
    }

    /// Whether `MSG_LOCK` fits one frame including its NUL, without allocating.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::frame::MAX_PAYLOAD_LEN;
    /// use soma_tmux_ipc::message::lifecycle::Lock;
    ///
    /// let command = vec![b'x'; MAX_PAYLOAD_LEN];
    /// let lock = Lock {
    ///     command: &command[..MAX_PAYLOAD_LEN - 1],
    /// };
    /// assert!(lock.fits());
    /// let too_long = Lock {
    ///     command: &command,
    /// };
    /// assert!(!too_long.fits());
    /// ```
    pub fn fits(&self) -> bool {
        let payload_len = self
            .command
            .len()
            + 1;
        payload_len <= MAX_PAYLOAD_LEN
    }
}

/// `MSG_READY`: the client is attached, with no payload.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::lifecycle::Ready;
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let message = Ready.encode();
/// assert_eq!(message.message_type(), MessageType::MSG_READY);
/// assert_eq!(Ready::decode(message.payload()), Ok(Ready));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ready;

impl Ready {
    /// Encodes the empty `MSG_READY` payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Ready;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let message = Ready.encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_READY);
    /// assert_eq!(message.payload(), b"");
    /// ```
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(MessageType::MSG_READY, Vec::new())
    }

    /// Decodes `MSG_READY`, requiring an empty payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Ready;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// assert_eq!(Ready::decode(b""), Ok(Ready));
    /// assert_eq!(Ready::decode(b"\0"), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        empty(payload)?;
        Ok(Self)
    }
}

/// `MSG_RESIZE`: the client terminal changed size, with no payload.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::lifecycle::Resize;
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let message = Resize.encode();
/// assert_eq!(message.message_type(), MessageType::MSG_RESIZE);
/// assert_eq!(Resize::decode(message.payload()), Ok(Resize));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resize;

impl Resize {
    /// Encodes the empty `MSG_RESIZE` payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Resize;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let message = Resize.encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_RESIZE);
    /// assert_eq!(message.payload(), b"");
    /// ```
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(MessageType::MSG_RESIZE, Vec::new())
    }

    /// Decodes `MSG_RESIZE`, requiring an empty payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Resize;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// assert_eq!(Resize::decode(b""), Ok(Resize));
    /// assert_eq!(Resize::decode(b"\0"), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        empty(payload)?;
        Ok(Self)
    }
}

/// `MSG_SHUTDOWN`: the server is shutting down, with no payload.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::lifecycle::Shutdown;
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let message = Shutdown.encode();
/// assert_eq!(message.message_type(), MessageType::MSG_SHUTDOWN);
/// assert_eq!(Shutdown::decode(message.payload()), Ok(Shutdown));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shutdown;

impl Shutdown {
    /// Encodes the empty `MSG_SHUTDOWN` payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Shutdown;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let message = Shutdown.encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_SHUTDOWN);
    /// assert_eq!(message.payload(), b"");
    /// ```
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(MessageType::MSG_SHUTDOWN, Vec::new())
    }

    /// Decodes `MSG_SHUTDOWN`, requiring an empty payload in the attached state.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Shutdown;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// assert_eq!(Shutdown::decode(b""), Ok(Shutdown));
    /// assert_eq!(Shutdown::decode(b"\0"), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        empty(payload)?;
        Ok(Self)
    }
}

/// `MSG_SUSPEND`: the client should suspend itself, with no payload.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::lifecycle::Suspend;
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let message = Suspend.encode();
/// assert_eq!(message.message_type(), MessageType::MSG_SUSPEND);
/// assert_eq!(Suspend::decode(message.payload()), Ok(Suspend));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Suspend;

impl Suspend {
    /// Encodes the empty `MSG_SUSPEND` payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Suspend;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let message = Suspend.encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_SUSPEND);
    /// assert_eq!(message.payload(), b"");
    /// ```
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(MessageType::MSG_SUSPEND, Vec::new())
    }

    /// Decodes `MSG_SUSPEND`, requiring an empty payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Suspend;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// assert_eq!(Suspend::decode(b""), Ok(Suspend));
    /// assert_eq!(Suspend::decode(b"\0"), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        empty(payload)?;
        Ok(Self)
    }
}

/// `MSG_UNLOCK`: the client finished its lock command, with no payload.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::lifecycle::Unlock;
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let message = Unlock.encode();
/// assert_eq!(message.message_type(), MessageType::MSG_UNLOCK);
/// assert_eq!(Unlock::decode(message.payload()), Ok(Unlock));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unlock;

impl Unlock {
    /// Encodes the empty `MSG_UNLOCK` payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Unlock;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let message = Unlock.encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_UNLOCK);
    /// assert_eq!(message.payload(), b"");
    /// ```
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(MessageType::MSG_UNLOCK, Vec::new())
    }

    /// Decodes `MSG_UNLOCK`, requiring an empty payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Unlock;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// assert_eq!(Unlock::decode(b""), Ok(Unlock));
    /// assert_eq!(Unlock::decode(b"\0"), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        empty(payload)?;
        Ok(Self)
    }
}

/// `MSG_WAKEUP`: the client resumed after suspension, with no payload.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::lifecycle::Wakeup;
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let message = Wakeup.encode();
/// assert_eq!(message.message_type(), MessageType::MSG_WAKEUP);
/// assert_eq!(Wakeup::decode(message.payload()), Ok(Wakeup));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wakeup;

impl Wakeup {
    /// Encodes the empty `MSG_WAKEUP` payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Wakeup;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let message = Wakeup.encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_WAKEUP);
    /// assert_eq!(message.payload(), b"");
    /// ```
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(MessageType::MSG_WAKEUP, Vec::new())
    }

    /// Decodes `MSG_WAKEUP`, requiring an empty payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Wakeup;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// assert_eq!(Wakeup::decode(b""), Ok(Wakeup));
    /// assert_eq!(Wakeup::decode(b"\0"), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        empty(payload)?;
        Ok(Self)
    }
}

/// `MSG_EXEC`: the command and shell that should replace the client process.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::lifecycle::Exec;
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let exec = Exec {
///     command: b"echo ready",
///     shell: b"/bin/sh",
/// };
/// let message = exec.encode();
/// assert_eq!(message.message_type(), MessageType::MSG_EXEC);
/// assert_eq!(Exec::decode(message.payload()), Ok(exec));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Exec<'a> {
    /// The `MSG_EXEC` command, without its trailing NUL.
    pub command: &'a [u8],
    /// The `MSG_EXEC` shell, without its trailing NUL.
    pub shell: &'a [u8],
}

impl<'a> Exec<'a> {
    /// Encodes `MSG_EXEC` as two consecutive NUL-terminated strings.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Exec;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let message = Exec {
    ///     command: b"echo ready",
    ///     shell: b"/bin/sh",
    /// }
    /// .encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_EXEC);
    /// assert_eq!(message.payload(), b"echo ready\0/bin/sh\0");
    /// ```
    pub fn encode(&self) -> Outgoing {
        let mut payload = Vec::new();
        push_c_string(&mut payload, self.command);
        push_c_string(&mut payload, self.shell);
        Outgoing::new(MessageType::MSG_EXEC, payload)
    }

    /// Decodes `MSG_EXEC`, requiring separate command and shell C strings and a final NUL.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Exec;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// let expected = Exec {
    ///     command: b"echo ready",
    ///     shell: b"/bin/sh",
    /// };
    /// assert_eq!(Exec::decode(b"echo ready\0/bin/sh\0"), Ok(expected));
    /// assert_eq!(Exec::decode(b"echo ready\0"), Err(PayloadError::String));
    /// ```
    pub fn decode(payload: &'a [u8]) -> Result<Self, PayloadError> {
        let command = c_string(payload)?;
        let shell = c_string(&payload[command.len() + 1..])?;
        Ok(Self {
            command,
            shell,
        })
    }
}

/// `MSG_FLAGS`: the client's updated flag bits.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::lifecycle::Flags;
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let flags = Flags {
///     flags: 0x8102_0304_0506_0708,
/// };
/// let message = flags.encode();
/// assert_eq!(message.message_type(), MessageType::MSG_FLAGS);
/// assert_eq!(Flags::decode(message.payload()), Ok(flags));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flags {
    /// The `MSG_FLAGS` native-endian 64-bit client flag bits.
    pub flags: u64,
}

impl Flags {
    /// Encodes `MSG_FLAGS` as eight native-endian bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Flags;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let message = Flags {
    ///     flags: 0x8102_0304_0506_0708,
    /// }
    /// .encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_FLAGS);
    /// assert_eq!(message.payload(), 0x8102_0304_0506_0708_u64.to_ne_bytes());
    /// ```
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(
            MessageType::MSG_FLAGS,
            self.flags
                .to_ne_bytes()
                .to_vec(),
        )
    }

    /// Decodes `MSG_FLAGS`, requiring exactly eight native-endian bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Flags;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// let payload = 0x8102_0304_0506_0708_u64.to_ne_bytes();
    /// assert_eq!(
    ///     Flags::decode(&payload),
    ///     Ok(Flags {
    ///         flags: 0x8102_0304_0506_0708
    ///     })
    /// );
    /// assert_eq!(Flags::decode(&payload[..7]), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        Ok(Self {
            flags: u64::from_ne_bytes(exact::<8>(payload)?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_version() {
        let message = Version.encode();
        assert_eq!(u32::from(message.message_type()), 12);
        assert_eq!(message.payload(), b"");
    }

    #[test]
    fn encode_detach() {
        let message = Detach {
            kill: false,
            session: b"session-\xfe",
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 201);
        assert_eq!(message.payload(), b"session-\xfe\0");
    }

    #[test]
    fn encode_detach_kill() {
        let message = Detach {
            kill: true,
            session: b"session-\xfe",
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 202);
        assert_eq!(message.payload(), b"session-\xfe\0");
    }

    /// `server-client.c:2303-2312` appends the optional message including its NUL after the status.
    #[test]
    fn encode_exit_with_message() {
        let message = Exit {
            status: 7,
            message: Some(b"reason-\xff"),
        }
        .encode();
        let expected = [&7_i32.to_ne_bytes()[..], &b"reason-\xff\0"[..]].concat();
        assert_eq!(u32::from(message.message_type()), 203);
        assert_eq!(message.payload(), expected);
    }

    /// `server-client.c:2303-2312` sends only the status when no message is present.
    #[test]
    fn encode_exit_status_only() {
        let message = Exit {
            status: 7,
            message: None,
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 203);
        assert_eq!(message.payload(), 7_i32.to_ne_bytes());
    }

    #[test]
    fn encode_exited() {
        let message = Exited.encode();
        assert_eq!(u32::from(message.message_type()), 204);
        assert_eq!(message.payload(), b"");
    }

    #[test]
    fn encode_exiting() {
        let message = Exiting.encode();
        assert_eq!(u32::from(message.message_type()), 205);
        assert_eq!(message.payload(), b"");
    }

    #[test]
    fn encode_lock() {
        let message = Lock {
            command: b"vlock",
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 206);
        assert_eq!(message.payload(), b"vlock\0");
    }

    #[test]
    fn encode_ready() {
        let message = Ready.encode();
        assert_eq!(u32::from(message.message_type()), 207);
        assert_eq!(message.payload(), b"");
    }

    #[test]
    fn encode_resize() {
        let message = Resize.encode();
        assert_eq!(u32::from(message.message_type()), 208);
        assert_eq!(message.payload(), b"");
    }

    #[test]
    fn encode_shutdown() {
        let message = Shutdown.encode();
        assert_eq!(u32::from(message.message_type()), 210);
        assert_eq!(message.payload(), b"");
    }

    #[test]
    fn encode_suspend() {
        let message = Suspend.encode();
        assert_eq!(u32::from(message.message_type()), 214);
        assert_eq!(message.payload(), b"");
    }

    #[test]
    fn encode_unlock() {
        let message = Unlock.encode();
        assert_eq!(u32::from(message.message_type()), 215);
        assert_eq!(message.payload(), b"");
    }

    #[test]
    fn encode_wakeup() {
        let message = Wakeup.encode();
        assert_eq!(u32::from(message.message_type()), 216);
        assert_eq!(message.payload(), b"");
    }

    #[test]
    fn encode_exec() {
        let message = Exec {
            command: b"cmd",
            shell: b"/bin/sh",
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 217);
        assert_eq!(message.payload(), b"cmd\0/bin/sh\0");
    }

    #[test]
    fn encode_flags() {
        let message = Flags {
            flags: 0x8102_0304_0506_0708,
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 218);
        assert_eq!(message.payload(), 0x8102_0304_0506_0708_u64.to_ne_bytes());
    }

    /// `client.c:653-654,660-661,771-772,777-778,785-786`: READY/VERSION/EXITED/SHUTDOWN/SUSPEND reject bytes.
    /// `server-client.c:2599-2600,2615-2616,2624-2625`: RESIZE/EXITING/WAKEUP/UNLOCK reject bytes.
    #[test]
    fn decode_unit_messages_requires_empty_payloads() {
        assert_eq!(Version::decode(b""), Ok(Version));
        assert_eq!(Exited::decode(b""), Ok(Exited));
        assert_eq!(Exiting::decode(b""), Ok(Exiting));
        assert_eq!(Ready::decode(b""), Ok(Ready));
        assert_eq!(Resize::decode(b""), Ok(Resize));
        assert_eq!(Shutdown::decode(b""), Ok(Shutdown));
        assert_eq!(Suspend::decode(b""), Ok(Suspend));
        assert_eq!(Unlock::decode(b""), Ok(Unlock));
        assert_eq!(Wakeup::decode(b""), Ok(Wakeup));

        assert_eq!(Version::decode(b"\0"), Err(PayloadError::Size));
        assert_eq!(Exited::decode(b"\0"), Err(PayloadError::Size));
        assert_eq!(Exiting::decode(b"\0"), Err(PayloadError::Size));
        assert_eq!(Ready::decode(b"\0"), Err(PayloadError::Size));
        assert_eq!(Resize::decode(b"\0"), Err(PayloadError::Size));
        assert_eq!(Shutdown::decode(b"\0"), Err(PayloadError::Size));
        assert_eq!(Suspend::decode(b"\0"), Err(PayloadError::Size));
        assert_eq!(Unlock::decode(b"\0"), Err(PayloadError::Size));
        assert_eq!(Wakeup::decode(b"\0"), Err(PayloadError::Size));
    }

    /// `client.c:670-673,734-737` requires exactly eight bytes and preserves all native-endian flags.
    #[test]
    fn decode_flags_requires_exact_width_and_uses_native_endian() {
        for payload in [&b""[..], &[0; 7][..], &[0; 9][..]] {
            assert_eq!(Flags::decode(payload), Err(PayloadError::Size));
        }
        assert_eq!(
            Flags::decode(&0x8102_0304_0506_0708_u64.to_ne_bytes()),
            Ok(Flags {
                flags: 0x8102_0304_0506_0708,
            })
        );
    }

    /// `client.c:743-744,798-799` rejects empty payloads and payloads not ending in NUL.
    #[test]
    fn decode_lock_and_detach_requires_a_final_nul() {
        for payload in [&b""[..], &b"abc"[..], &b"a\0tail"[..]] {
            assert_eq!(Lock::decode(payload), Err(PayloadError::String));
            for kind in [MessageType::MSG_DETACH, MessageType::MSG_DETACHKILL] {
                assert_eq!(Detach::decode(kind, payload), Err(PayloadError::String));
            }
        }
    }

    /// `client.c:746,801` consumes only the first C string, without requiring UTF-8.
    #[test]
    fn decode_lock_and_detach_borrows_bytes_before_the_first_nul() {
        for (payload, value) in
            [(&b"a\0"[..], &b"a"[..]), (&b"raw-\xff\0tail\0"[..], &b"raw-\xff"[..]), (&b"\0"[..], &b""[..])]
        {
            assert_eq!(
                Lock::decode(payload),
                Ok(Lock {
                    command: value
                })
            );
            assert_eq!(
                Detach::decode(MessageType::MSG_DETACH, payload),
                Ok(Detach {
                    kill: false,
                    session: value,
                })
            );
            assert_eq!(
                Detach::decode(MessageType::MSG_DETACHKILL, payload),
                Ok(Detach {
                    kill: true,
                    session: value,
                })
            );
        }
    }

    /// `client.c:600-601` rejects a partial exit status, but permits an entirely empty payload.
    #[test]
    fn decode_exit_rejects_partial_status() {
        for payload in [&[0; 1][..], &[0; 2][..], &[0; 3][..]] {
            assert_eq!(Exit::decode(payload), Err(PayloadError::Size));
        }
    }

    /// `client.c:603-608` leaves absent status and message updates unset.
    #[test]
    fn decode_exit_preserves_absent_updates() {
        assert_eq!(
            Exit::decode(b""),
            Ok(ExitUpdate {
                status: None,
                message: None,
            })
        );
        assert_eq!(
            Exit::decode(&7_i32.to_ne_bytes()),
            Ok(ExitUpdate {
                status: Some(7),
                message: None,
            })
        );
        assert_eq!(
            Exit::decode(&(-0x0102_0304_i32).to_ne_bytes()),
            Ok(ExitUpdate {
                status: Some(-0x0102_0304),
                message: None,
            })
        );
    }

    /// `client.c:608-616` overwrites the final tail byte with NUL and keeps any earlier C-string boundary.
    #[test]
    fn decode_exit_discards_the_final_byte_and_stops_at_the_first_nul() {
        for (tail, value) in [
            (&b"x"[..], &b""[..]),
            (&b"\0"[..], &b""[..]),
            (&b"ab\0"[..], &b"ab"[..]),
            (&b"abc"[..], &b"ab"[..]),
            (&b"ab\0ignored!"[..], &b"ab"[..]),
            (&b"reason-\xff\0"[..], &b"reason-\xff"[..]),
        ] {
            let payload = [&7_i32.to_ne_bytes()[..], tail].concat();
            assert_eq!(
                Exit::decode(&payload),
                Ok(ExitUpdate {
                    status: Some(7),
                    message: Some(value),
                })
            );
        }
    }

    /// `client.c:755-757` rejects empty, unterminated and single-string payloads.
    #[test]
    fn decode_exec_requires_two_c_strings_and_a_final_nul() {
        for payload in [&b""[..], &b"cmd"[..], &b"cmd\0"[..], &b"cmd\0sh"[..], &b"\0"[..]] {
            assert_eq!(Exec::decode(payload), Err(PayloadError::String));
        }
    }

    /// `client.c:758-759` consumes the first command and shell C strings, ignoring later bytes.
    #[test]
    fn decode_exec_borrows_the_first_two_strings() {
        for (payload, command, shell) in [
            (&b"cmd\0/bin/sh\0"[..], &b"cmd"[..], &b"/bin/sh"[..]),
            (&b"cmd\0sh\0x\0"[..], &b"cmd"[..], &b"sh"[..]),
            (&b"cmd-\xff\0sh-\xfe\0"[..], &b"cmd-\xff"[..], &b"sh-\xfe"[..]),
            (&b"\0\0"[..], &b""[..], &b""[..]),
            (&b"cmd\0\0"[..], &b"cmd"[..], &b""[..]),
        ] {
            assert_eq!(
                Exec::decode(payload),
                Ok(Exec {
                    command,
                    shell
                })
            );
        }
    }

    /// `server-fn.c:208` includes the trailing NUL in the inclusive imsg payload bound.
    #[test]
    fn lock_fits_includes_its_terminator() {
        let command = vec![b'x'; MAX_PAYLOAD_LEN];
        assert!(
            Lock {
                command: &command[..MAX_PAYLOAD_LEN - 1]
            }
            .fits()
        );
        assert!(
            !Lock {
                command: &command
            }
            .fits()
        );
    }
}
