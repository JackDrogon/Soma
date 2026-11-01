//! File transfer: the nine `msg_read_*` and `msg_write_*` messages of upstream `tmux-protocol.h` and `file.c`.

use std::io;

use crate::frame::MAX_PAYLOAD_LEN;
use crate::message_type::MessageType;
use crate::outgoing::Outgoing;
use crate::payload::{PayloadError, exact, int_fields, push_c_string};

/// Largest data chunk of one `MSG_READ`/`MSG_WRITE`: one frame minus the stream number (upstream file.c).
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::frame::MAX_PAYLOAD_LEN;
/// use soma_tmux_ipc::message::file::{MAX_DATA_LEN, ReadData};
///
/// assert_eq!(MAX_DATA_LEN, 16_364);
/// let data = vec![0; MAX_DATA_LEN];
/// let message = ReadData {
///     stream: 7,
///     data: &data,
/// }
/// .encode();
/// assert_eq!(
///     message
///         .payload()
///         .len(),
///     MAX_PAYLOAD_LEN
/// );
/// assert!(message.fits());
/// ```
pub const MAX_DATA_LEN: usize = MAX_PAYLOAD_LEN - size_of::<i32>();

/// `MSG_READ_OPEN`: upstream `struct msg_read_open` followed by an optional path.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::file::ReadOpen;
///
/// let open = ReadOpen {
///     stream: 7,
///     fd: -1,
///     path: Some(b"input"),
/// };
/// let message = open.encode();
/// assert_eq!(ReadOpen::decode(message.payload()), Ok(open));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadOpen<'a> {
    /// The `msg_read_open` stream number.
    pub stream: i32,
    /// The `msg_read_open` descriptor selector, with -1 selecting the path.
    pub fd: i32,
    /// The `MSG_READ_OPEN` path without its NUL, or no trailing bytes for `None`.
    pub path: Option<&'a [u8]>,
}

impl<'a> ReadOpen<'a> {
    /// Encodes `MSG_READ_OPEN`, appending one NUL only when a path is supplied.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::ReadOpen;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let open = ReadOpen {
    ///     stream: 7,
    ///     fd: -1,
    ///     path: Some(b"input"),
    /// };
    /// let message = open.encode();
    /// let mut expected = [7_i32.to_ne_bytes(), (-1_i32).to_ne_bytes()].concat();
    /// expected.extend_from_slice(b"input\0");
    /// assert_eq!(message.message_type(), MessageType::MSG_READ_OPEN);
    /// assert_eq!(message.payload(), expected);
    /// ```
    pub fn encode(&self) -> Outgoing {
        let mut payload = self
            .stream
            .to_ne_bytes()
            .to_vec();
        payload.extend_from_slice(
            &self
                .fd
                .to_ne_bytes(),
        );
        if let Some(path) = self.path {
            push_c_string(&mut payload, path);
        }
        Outgoing::new(MessageType::MSG_READ_OPEN, payload)
    }

    /// Decodes `MSG_READ_OPEN`, requiring its two native-endian integers.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::ReadOpen;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// let mut payload = [7_i32.to_ne_bytes(), (-1_i32).to_ne_bytes()].concat();
    /// payload.extend_from_slice(b"input\0ignored");
    /// let open = ReadOpen::decode(&payload).unwrap();
    /// assert_eq!(
    ///     open,
    ///     ReadOpen {
    ///         stream: 7,
    ///         fd: -1,
    ///         path: Some(b"input")
    ///     }
    /// );
    /// assert_eq!(ReadOpen::decode(&[0; 7]), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &'a [u8]) -> Result<Self, PayloadError> {
        let ([stream, fd], tail) = int_fields::<2>(payload).ok_or(PayloadError::Size)?;
        Ok(Self {
            stream,
            fd,
            path: decode_path(tail),
        })
    }

    /// The path opened for `MSG_READ_OPEN`, with an absent wire path meaning `-`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::ReadOpen;
    ///
    /// let open = ReadOpen {
    ///     stream: 7,
    ///     fd: -1,
    ///     path: None,
    /// };
    /// assert_eq!(open.path(), b"-");
    /// let named = ReadOpen {
    ///     path: Some(b"input"),
    ///     ..open
    /// };
    /// assert_eq!(named.path(), b"input");
    /// let empty = ReadOpen {
    ///     path: Some(b""),
    ///     ..open
    /// };
    /// assert_eq!(empty.path(), b"");
    /// ```
    pub fn path(&self) -> &'a [u8] {
        self.path
            .unwrap_or(b"-")
    }
}

/// `MSG_READ`: upstream `struct msg_read_data` followed by raw data.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::file::ReadData;
///
/// let read = ReadData {
///     stream: 7,
///     data: b"a\0\xff",
/// };
/// let message = read.encode();
/// assert_eq!(ReadData::decode(message.payload()), Ok(read));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadData<'a> {
    /// The `msg_read_data` stream number.
    pub stream: i32,
    /// The `MSG_READ` bytes, including any embedded NULs.
    pub data: &'a [u8],
}

impl<'a> ReadData<'a> {
    /// Encodes `MSG_READ` as its native-endian stream number followed by raw data.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::ReadData;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let read = ReadData {
    ///     stream: 7,
    ///     data: b"a\0\xff",
    /// };
    /// let message = read.encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_READ);
    /// assert_eq!(message.payload(), [&7_i32.to_ne_bytes()[..], b"a\0\xff"].concat());
    /// ```
    pub fn encode(&self) -> Outgoing {
        let mut payload = Vec::with_capacity(
            size_of::<i32>()
                + self
                    .data
                    .len(),
        );
        payload.extend_from_slice(
            &self
                .stream
                .to_ne_bytes(),
        );
        payload.extend_from_slice(self.data);
        Outgoing::new(MessageType::MSG_READ, payload)
    }

    /// Decodes `MSG_READ`, requiring a complete stream number and preserving the tail.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::ReadData;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// let payload = [&7_i32.to_ne_bytes()[..], b"a\0\xff"].concat();
    /// let read = ReadData::decode(&payload).unwrap();
    /// assert_eq!(
    ///     read,
    ///     ReadData {
    ///         stream: 7,
    ///         data: b"a\0\xff"
    ///     }
    /// );
    /// assert_eq!(ReadData::decode(&[0; 3]), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &'a [u8]) -> Result<Self, PayloadError> {
        let ([stream], data) = int_fields::<1>(payload).ok_or(PayloadError::Size)?;
        Ok(Self {
            stream,
            data,
        })
    }
}

/// `MSG_READ_DONE`: upstream `struct msg_read_done` carrying stream and errno.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::file::ReadDone;
///
/// let done = ReadDone {
///     stream: 7,
///     error: 0,
/// };
/// let message = done.encode();
/// assert_eq!(ReadDone::decode(message.payload()), Ok(done));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadDone {
    /// The `msg_read_done` stream number.
    pub stream: i32,
    /// The `msg_read_done` errno, with zero meaning success.
    pub error: i32,
}

impl ReadDone {
    /// Encodes `MSG_READ_DONE` as two native-endian integers.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::ReadDone;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let done = ReadDone {
    ///     stream: 7,
    ///     error: 2,
    /// };
    /// let message = done.encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_READ_DONE);
    /// assert_eq!(message.payload(), [7_i32.to_ne_bytes(), 2_i32.to_ne_bytes()].concat());
    /// ```
    pub fn encode(&self) -> Outgoing {
        let mut payload = self
            .stream
            .to_ne_bytes()
            .to_vec();
        payload.extend_from_slice(
            &self
                .error
                .to_ne_bytes(),
        );
        Outgoing::new(MessageType::MSG_READ_DONE, payload)
    }

    /// Decodes `MSG_READ_DONE`, requiring exactly eight bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::ReadDone;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// let payload = [7_i32.to_ne_bytes(), 2_i32.to_ne_bytes()].concat();
    /// assert_eq!(
    ///     ReadDone::decode(&payload),
    ///     Ok(ReadDone {
    ///         stream: 7,
    ///         error: 2
    ///     })
    /// );
    /// assert_eq!(ReadDone::decode(&[0; 9]), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        let bytes = exact::<8>(payload)?;
        let (fields, _) = bytes.as_chunks::<4>();
        Ok(Self {
            stream: i32::from_ne_bytes(fields[0]),
            error: i32::from_ne_bytes(fields[1]),
        })
    }

    /// The `MSG_READ_DONE` result, preserving a nonzero wire errno as an OS error.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::ReadDone;
    ///
    /// let done = ReadDone {
    ///     stream: 7,
    ///     error: 0,
    /// };
    /// assert!(
    ///     done.result()
    ///         .is_ok()
    /// );
    /// let failed = ReadDone {
    ///     error: 2,
    ///     ..done
    /// };
    /// let error = failed
    ///     .result()
    ///     .unwrap_err();
    /// assert_eq!(error.raw_os_error(), Some(2));
    /// ```
    pub fn result(&self) -> io::Result<()> {
        file_result(self.error)
    }
}

/// `MSG_WRITE_OPEN`: upstream `struct msg_write_open` followed by an optional path.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::file::WriteOpen;
///
/// let open = WriteOpen {
///     stream: 7,
///     fd: -1,
///     flags: 0x400,
///     path: Some(b"output"),
/// };
/// let message = open.encode();
/// assert_eq!(WriteOpen::decode(message.payload()), Ok(open));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteOpen<'a> {
    /// The `msg_write_open` stream number.
    pub stream: i32,
    /// The `msg_write_open` descriptor selector, with -1 selecting the path.
    pub fd: i32,
    /// The `msg_write_open` native open flags.
    pub flags: i32,
    /// The `MSG_WRITE_OPEN` path without its NUL, or no trailing bytes for `None`.
    pub path: Option<&'a [u8]>,
}

impl<'a> WriteOpen<'a> {
    /// Encodes `MSG_WRITE_OPEN`, appending one NUL only when a path is supplied.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::WriteOpen;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let open = WriteOpen {
    ///     stream: 7,
    ///     fd: -1,
    ///     flags: 0x400,
    ///     path: Some(b"output"),
    /// };
    /// let message = open.encode();
    /// let mut expected =
    ///     [7_i32.to_ne_bytes(), (-1_i32).to_ne_bytes(), 0x400_i32.to_ne_bytes()].concat();
    /// expected.extend_from_slice(b"output\0");
    /// assert_eq!(message.message_type(), MessageType::MSG_WRITE_OPEN);
    /// assert_eq!(message.payload(), expected);
    /// ```
    pub fn encode(&self) -> Outgoing {
        let mut payload = self
            .stream
            .to_ne_bytes()
            .to_vec();
        payload.extend_from_slice(
            &self
                .fd
                .to_ne_bytes(),
        );
        payload.extend_from_slice(
            &self
                .flags
                .to_ne_bytes(),
        );
        if let Some(path) = self.path {
            push_c_string(&mut payload, path);
        }
        Outgoing::new(MessageType::MSG_WRITE_OPEN, payload)
    }

    /// Decodes `MSG_WRITE_OPEN`, requiring its three native-endian integers.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::WriteOpen;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// let mut payload =
    ///     [7_i32.to_ne_bytes(), (-1_i32).to_ne_bytes(), 0x400_i32.to_ne_bytes()].concat();
    /// payload.extend_from_slice(b"output\0ignored");
    /// let open = WriteOpen::decode(&payload).unwrap();
    /// assert_eq!(
    ///     open,
    ///     WriteOpen {
    ///         stream: 7,
    ///         fd: -1,
    ///         flags: 0x400,
    ///         path: Some(b"output")
    ///     }
    /// );
    /// assert_eq!(WriteOpen::decode(&[0; 11]), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &'a [u8]) -> Result<Self, PayloadError> {
        let ([stream, fd, flags], tail) = int_fields::<3>(payload).ok_or(PayloadError::Size)?;
        Ok(Self {
            stream,
            fd,
            flags,
            path: decode_path(tail),
        })
    }

    /// The path opened for `MSG_WRITE_OPEN`, with an absent wire path meaning `-`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::WriteOpen;
    ///
    /// let open = WriteOpen {
    ///     stream: 7,
    ///     fd: -1,
    ///     flags: 0x400,
    ///     path: None,
    /// };
    /// assert_eq!(open.path(), b"-");
    /// let named = WriteOpen {
    ///     path: Some(b"output"),
    ///     ..open
    /// };
    /// assert_eq!(named.path(), b"output");
    /// let empty = WriteOpen {
    ///     path: Some(b""),
    ///     ..open
    /// };
    /// assert_eq!(empty.path(), b"");
    /// ```
    pub fn path(&self) -> &'a [u8] {
        self.path
            .unwrap_or(b"-")
    }
}

/// `MSG_WRITE`: upstream `struct msg_write_data` followed by raw data.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::file::WriteData;
///
/// let write = WriteData {
///     stream: 7,
///     data: b"a\0\xff",
/// };
/// let message = write.encode();
/// assert_eq!(WriteData::decode(message.payload()), Ok(write));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteData<'a> {
    /// The `msg_write_data` stream number.
    pub stream: i32,
    /// The `MSG_WRITE` bytes, including any embedded NULs.
    pub data: &'a [u8],
}

impl<'a> WriteData<'a> {
    /// Encodes `MSG_WRITE` as its native-endian stream number followed by raw data.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::WriteData;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let write = WriteData {
    ///     stream: 7,
    ///     data: b"a\0\xff",
    /// };
    /// let message = write.encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_WRITE);
    /// assert_eq!(message.payload(), [&7_i32.to_ne_bytes()[..], b"a\0\xff"].concat());
    /// ```
    pub fn encode(&self) -> Outgoing {
        let mut payload = Vec::with_capacity(
            size_of::<i32>()
                + self
                    .data
                    .len(),
        );
        payload.extend_from_slice(
            &self
                .stream
                .to_ne_bytes(),
        );
        payload.extend_from_slice(self.data);
        Outgoing::new(MessageType::MSG_WRITE, payload)
    }

    /// Decodes `MSG_WRITE`, requiring a complete stream number and preserving the tail.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::WriteData;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// let payload = [&7_i32.to_ne_bytes()[..], b"a\0\xff"].concat();
    /// let write = WriteData::decode(&payload).unwrap();
    /// assert_eq!(
    ///     write,
    ///     WriteData {
    ///         stream: 7,
    ///         data: b"a\0\xff"
    ///     }
    /// );
    /// assert_eq!(WriteData::decode(&[0; 3]), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &'a [u8]) -> Result<Self, PayloadError> {
        let ([stream], data) = int_fields::<1>(payload).ok_or(PayloadError::Size)?;
        Ok(Self {
            stream,
            data,
        })
    }
}

/// `MSG_WRITE_READY`: upstream `struct msg_write_ready` carrying stream and errno.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::file::WriteReady;
///
/// let ready = WriteReady {
///     stream: 7,
///     error: 0,
/// };
/// let message = ready.encode();
/// assert_eq!(WriteReady::decode(message.payload()), Ok(ready));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteReady {
    /// The `msg_write_ready` stream number.
    pub stream: i32,
    /// The `msg_write_ready` errno, with zero meaning success.
    pub error: i32,
}

impl WriteReady {
    /// Encodes `MSG_WRITE_READY` as two native-endian integers.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::WriteReady;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let ready = WriteReady {
    ///     stream: 7,
    ///     error: 2,
    /// };
    /// let message = ready.encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_WRITE_READY);
    /// assert_eq!(message.payload(), [7_i32.to_ne_bytes(), 2_i32.to_ne_bytes()].concat());
    /// ```
    pub fn encode(&self) -> Outgoing {
        let mut payload = self
            .stream
            .to_ne_bytes()
            .to_vec();
        payload.extend_from_slice(
            &self
                .error
                .to_ne_bytes(),
        );
        Outgoing::new(MessageType::MSG_WRITE_READY, payload)
    }

    /// Decodes `MSG_WRITE_READY`, requiring exactly eight bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::WriteReady;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// let payload = [7_i32.to_ne_bytes(), 2_i32.to_ne_bytes()].concat();
    /// assert_eq!(
    ///     WriteReady::decode(&payload),
    ///     Ok(WriteReady {
    ///         stream: 7,
    ///         error: 2
    ///     })
    /// );
    /// assert_eq!(WriteReady::decode(&[0; 9]), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        let bytes = exact::<8>(payload)?;
        let (fields, _) = bytes.as_chunks::<4>();
        Ok(Self {
            stream: i32::from_ne_bytes(fields[0]),
            error: i32::from_ne_bytes(fields[1]),
        })
    }

    /// The `MSG_WRITE_READY` result, preserving a nonzero wire errno as an OS error.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::WriteReady;
    ///
    /// let ready = WriteReady {
    ///     stream: 7,
    ///     error: 0,
    /// };
    /// assert!(
    ///     ready
    ///         .result()
    ///         .is_ok()
    /// );
    /// let failed = WriteReady {
    ///     error: 2,
    ///     ..ready
    /// };
    /// let error = failed
    ///     .result()
    ///     .unwrap_err();
    /// assert_eq!(error.raw_os_error(), Some(2));
    /// ```
    pub fn result(&self) -> io::Result<()> {
        file_result(self.error)
    }
}

/// `MSG_WRITE_CLOSE`: upstream `struct msg_write_close` identifying the stream to close.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::file::WriteClose;
///
/// let close = WriteClose {
///     stream: 7,
/// };
/// let message = close.encode();
/// assert_eq!(WriteClose::decode(message.payload()), Ok(close));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteClose {
    /// The `msg_write_close` stream number.
    pub stream: i32,
}

impl WriteClose {
    /// Encodes `MSG_WRITE_CLOSE` as one native-endian integer.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::WriteClose;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let close = WriteClose {
    ///     stream: 7,
    /// };
    /// let message = close.encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_WRITE_CLOSE);
    /// assert_eq!(message.payload(), 7_i32.to_ne_bytes());
    /// ```
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(
            MessageType::MSG_WRITE_CLOSE,
            self.stream
                .to_ne_bytes()
                .to_vec(),
        )
    }

    /// Decodes `MSG_WRITE_CLOSE`, requiring exactly four bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::WriteClose;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// assert_eq!(
    ///     WriteClose::decode(&7_i32.to_ne_bytes()),
    ///     Ok(WriteClose {
    ///         stream: 7
    ///     })
    /// );
    /// assert_eq!(WriteClose::decode(&[0; 5]), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        Ok(Self {
            stream: i32::from_ne_bytes(exact::<4>(payload)?),
        })
    }
}

/// `MSG_READ_CANCEL`: upstream `struct msg_read_cancel` identifying the stream to cancel.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::file::ReadCancel;
///
/// let cancel = ReadCancel {
///     stream: 7,
/// };
/// let message = cancel.encode();
/// assert_eq!(ReadCancel::decode(message.payload()), Ok(cancel));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadCancel {
    /// The `msg_read_cancel` stream number.
    pub stream: i32,
}

impl ReadCancel {
    /// Encodes `MSG_READ_CANCEL` as one native-endian integer.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::ReadCancel;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let cancel = ReadCancel {
    ///     stream: 7,
    /// };
    /// let message = cancel.encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_READ_CANCEL);
    /// assert_eq!(message.payload(), 7_i32.to_ne_bytes());
    /// ```
    pub fn encode(&self) -> Outgoing {
        Outgoing::new(
            MessageType::MSG_READ_CANCEL,
            self.stream
                .to_ne_bytes()
                .to_vec(),
        )
    }

    /// Decodes `MSG_READ_CANCEL`, requiring exactly four bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::ReadCancel;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// assert_eq!(
    ///     ReadCancel::decode(&7_i32.to_ne_bytes()),
    ///     Ok(ReadCancel {
    ///         stream: 7
    ///     })
    /// );
    /// assert_eq!(ReadCancel::decode(&[0; 5]), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        Ok(Self {
            stream: i32::from_ne_bytes(exact::<4>(payload)?),
        })
    }
}

/// `MSG_WRITE_DONE`: upstream `struct msg_write_done` carrying stream and errno.
///
/// # Examples
///
/// ```
/// use soma_tmux_ipc::message::file::WriteDone;
///
/// let done = WriteDone {
///     stream: 7,
///     error: 0,
/// };
/// let message = done.encode();
/// assert_eq!(WriteDone::decode(message.payload()), Ok(done));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteDone {
    /// The `msg_write_done` stream number.
    pub stream: i32,
    /// The `msg_write_done` errno, with zero meaning success.
    pub error: i32,
}

impl WriteDone {
    /// Encodes `MSG_WRITE_DONE` as two native-endian integers.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::WriteDone;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// let done = WriteDone {
    ///     stream: 7,
    ///     error: 2,
    /// };
    /// let message = done.encode();
    /// assert_eq!(message.message_type(), MessageType::MSG_WRITE_DONE);
    /// assert_eq!(message.payload(), [7_i32.to_ne_bytes(), 2_i32.to_ne_bytes()].concat());
    /// ```
    pub fn encode(&self) -> Outgoing {
        let mut payload = self
            .stream
            .to_ne_bytes()
            .to_vec();
        payload.extend_from_slice(
            &self
                .error
                .to_ne_bytes(),
        );
        Outgoing::new(MessageType::MSG_WRITE_DONE, payload)
    }

    /// Decodes `MSG_WRITE_DONE`, requiring exactly eight bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::WriteDone;
    /// use soma_tmux_ipc::payload::PayloadError;
    ///
    /// let payload = [7_i32.to_ne_bytes(), 2_i32.to_ne_bytes()].concat();
    /// assert_eq!(
    ///     WriteDone::decode(&payload),
    ///     Ok(WriteDone {
    ///         stream: 7,
    ///         error: 2
    ///     })
    /// );
    /// assert_eq!(WriteDone::decode(&[0; 9]), Err(PayloadError::Size));
    /// ```
    pub fn decode(payload: &[u8]) -> Result<Self, PayloadError> {
        let bytes = exact::<8>(payload)?;
        let (fields, _) = bytes.as_chunks::<4>();
        Ok(Self {
            stream: i32::from_ne_bytes(fields[0]),
            error: i32::from_ne_bytes(fields[1]),
        })
    }

    /// The `MSG_WRITE_DONE` result, preserving a nonzero wire errno as an OS error.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::file::WriteDone;
    ///
    /// let done = WriteDone {
    ///     stream: 7,
    ///     error: 0,
    /// };
    /// assert!(
    ///     done.result()
    ///         .is_ok()
    /// );
    /// let failed = WriteDone {
    ///     error: 2,
    ///     ..done
    /// };
    /// let error = failed
    ///     .result()
    ///     .unwrap_err();
    /// assert_eq!(error.raw_os_error(), Some(2));
    /// ```
    pub fn result(&self) -> io::Result<()> {
        file_result(self.error)
    }
}

/// The path after a file message's fixed fields, up to its first NUL; an empty tail means no path was sent.
fn decode_path(tail: &[u8]) -> Option<&[u8]> {
    if tail.is_empty() {
        return None;
    }
    // File paths, unlike identify strings, need not end in NUL on receipt.
    let end = tail
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(tail.len());
    Some(&tail[..end])
}

/// A file message's `error` field: zero is success, anything else the peer's errno.
fn file_result(error: i32) -> io::Result<()> {
    if error == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `file.c:422-431` sends two native integers followed by the path and one NUL.
    #[test]
    fn encode_read_open() {
        let message = ReadOpen {
            stream: 0x0102_0304,
            fd: -1,
            path: Some(b"/tmp/x"),
        }
        .encode();
        let mut expected = [0x0102_0304_i32.to_ne_bytes(), (-1_i32).to_ne_bytes()].concat();
        expected.extend_from_slice(b"/tmp/x\0");
        assert_eq!(u32::from(message.message_type()), 300);
        assert_eq!(message.payload(), expected);
    }

    /// Raw path bytes must survive encoding without UTF-8 conversion.
    #[test]
    fn encode_read_open_preserves_non_utf8_path() {
        // Given
        let open = ReadOpen {
            stream: 7,
            fd: -1,
            path: Some(b"p\xff"),
        };
        let mut expected = [7_i32.to_ne_bytes(), (-1_i32).to_ne_bytes()].concat();
        expected.extend_from_slice(b"p\xff\0");

        // When
        let message = open.encode();

        // Then
        assert_eq!(u32::from(message.message_type()), 300);
        assert_eq!(message.payload(), expected);
    }

    /// `file.c:746-750` sends the stream number followed by unmodified read bytes.
    #[test]
    fn encode_read_data() {
        let message = ReadData {
            stream: -0x0102_0304,
            data: b"raw\0\xff",
        }
        .encode();
        let mut expected = (-0x0102_0304_i32)
            .to_ne_bytes()
            .to_vec();
        expected.extend_from_slice(b"raw\0\xff");
        assert_eq!(u32::from(message.message_type()), 301);
        assert_eq!(message.payload(), expected);
    }

    /// `file.c:815-818` sends a read completion's stream number and errno.
    #[test]
    fn encode_read_done() {
        let message = ReadDone {
            stream: -0x0102_0304,
            error: 2,
        }
        .encode();
        let expected = [(-0x0102_0304_i32).to_ne_bytes(), 2_i32.to_ne_bytes()].concat();
        assert_eq!(u32::from(message.message_type()), 302);
        assert_eq!(message.payload(), expected);
    }

    /// `file.c:343-353` sends explicit `-\0`; `file.c:249-252` sends no path for fixed output streams.
    #[test]
    fn encode_write_open() {
        let open = WriteOpen {
            stream: 3,
            fd: 1,
            flags: 0,
            path: Some(b"-"),
        };
        let message = open.encode();
        let header = [3_i32.to_ne_bytes(), 1_i32.to_ne_bytes(), 0_i32.to_ne_bytes()].concat();
        let mut expected = header.clone();
        expected.extend_from_slice(b"-\0");
        assert_eq!(u32::from(message.message_type()), 303);
        assert_eq!(message.payload(), expected);

        let message = WriteOpen {
            path: None,
            ..open
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 303);
        assert_eq!(message.payload(), header);
        assert_eq!(
            message
                .payload()
                .len(),
            12
        );
    }

    /// Nonzero open flags and raw path bytes are independent wire fields.
    #[test]
    fn encode_write_open_preserves_flags_and_non_utf8_path() {
        // Given
        let open = WriteOpen {
            stream: 7,
            fd: -1,
            flags: 0x400,
            path: Some(b"path\xff"),
        };
        let mut expected = [7_i32.to_ne_bytes(), (-1_i32).to_ne_bytes(), 0x400_i32.to_ne_bytes()].concat();
        expected.extend_from_slice(b"path\xff\0");

        // When
        let message = open.encode();

        // Then
        assert_eq!(u32::from(message.message_type()), 303);
        assert_eq!(message.payload(), expected);
    }

    /// `file.c:488-492` sends the stream number followed by unmodified write bytes.
    #[test]
    fn encode_write_data() {
        let message = WriteData {
            stream: -0x0102_0304,
            data: b"raw\0\xff",
        }
        .encode();
        let mut expected = (-0x0102_0304_i32)
            .to_ne_bytes()
            .to_vec();
        expected.extend_from_slice(b"raw\0\xff");
        assert_eq!(u32::from(message.message_type()), 304);
        assert_eq!(message.payload(), expected);
    }

    /// `file.c:658-661` sends the opened stream number and errno.
    #[test]
    fn encode_write_ready() {
        let message = WriteReady {
            stream: -0x0102_0304,
            error: 2,
        }
        .encode();
        let expected = [(-0x0102_0304_i32).to_ne_bytes(), 2_i32.to_ne_bytes()].concat();
        assert_eq!(u32::from(message.message_type()), 305);
        assert_eq!(message.payload(), expected);
    }

    /// `file.c:503-504` sends only the stream number when closing a write.
    #[test]
    fn encode_write_close() {
        let message = WriteClose {
            stream: -0x0102_0304,
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 306);
        assert_eq!(message.payload(), (-0x0102_0304_i32).to_ne_bytes());
    }

    /// `file.c:458-459` sends only the stream number when cancelling a read.
    #[test]
    fn encode_read_cancel() {
        let message = ReadCancel {
            stream: -0x0102_0304,
        }
        .encode();
        assert_eq!(u32::from(message.message_type()), 307);
        assert_eq!(message.payload(), (-0x0102_0304_i32).to_ne_bytes());
    }

    /// `file.c:547-549` sends a write completion's stream number and errno.
    #[test]
    fn encode_write_done() {
        let message = WriteDone {
            stream: -0x0102_0304,
            error: 2,
        }
        .encode();
        let expected = [(-0x0102_0304_i32).to_ne_bytes(), 2_i32.to_ne_bytes()].concat();
        assert_eq!(u32::from(message.message_type()), 308);
        assert_eq!(message.payload(), expected);
    }

    /// `file.c:771-772` rejects headers shorter than eight bytes; `file.c:773-776` distinguishes absent paths.
    #[test]
    fn decode_read_open_requires_header_and_preserves_path_presence() {
        assert_eq!(ReadOpen::decode(&[0; 7]), Err(PayloadError::Size));
        assert_eq!(ReadOpen::decode(b""), Err(PayloadError::Size));
        for (tail, path, opened) in [
            (b"".as_slice(), None, b"-".as_slice()),
            (b"\0", Some(b"".as_slice()), b""),
            (b"abc", Some(b"abc".as_slice()), b"abc"),
            (b"ab\0cd\0", Some(b"ab".as_slice()), b"ab"),
            (b"/tmp/\xff\0", Some(b"/tmp/\xff".as_slice()), b"/tmp/\xff"),
        ] {
            let mut payload = [(-0x0102_0304_i32).to_ne_bytes(), (-1_i32).to_ne_bytes()].concat();
            payload.extend_from_slice(tail);
            let message = ReadOpen::decode(&payload).unwrap();
            assert_eq!(
                message,
                ReadOpen {
                    stream: -0x0102_0304,
                    fd: -1,
                    path
                }
            );
            assert_eq!(message.path(), opened);
        }
    }

    /// `file.c:614-615` rejects headers shorter than twelve bytes; `file.c:616-619` distinguishes absent paths.
    #[test]
    fn decode_write_open_requires_header_and_preserves_path_presence() {
        assert_eq!(WriteOpen::decode(&[0; 11]), Err(PayloadError::Size));
        assert_eq!(WriteOpen::decode(b""), Err(PayloadError::Size));
        for (tail, path, opened) in [
            (b"".as_slice(), None, b"-".as_slice()),
            (b"\0", Some(b"".as_slice()), b""),
            (b"abc", Some(b"abc".as_slice()), b"abc"),
            (b"ab\0cd\0", Some(b"ab".as_slice()), b"ab"),
            (b"/tmp/\xff\0", Some(b"/tmp/\xff".as_slice()), b"/tmp/\xff"),
        ] {
            let mut payload =
                [7_i32.to_ne_bytes(), (-1_i32).to_ne_bytes(), (-0x0102_0304_i32).to_ne_bytes()].concat();
            payload.extend_from_slice(tail);
            let message = WriteOpen::decode(&payload).unwrap();
            assert_eq!(
                message,
                WriteOpen {
                    stream: 7,
                    fd: -1,
                    flags: -0x0102_0304,
                    path
                }
            );
            assert_eq!(message.path(), opened);
        }
    }

    /// `file.c:892-893` rejects headers shorter than four bytes; `file.c:889-890,900` preserves the raw tail.
    #[test]
    fn decode_read_data_requires_stream_and_preserves_raw_bytes() {
        assert_eq!(ReadData::decode(&[0; 3]), Err(PayloadError::Size));
        assert_eq!(ReadData::decode(b""), Err(PayloadError::Size));
        for data in [b"".as_slice(), b"a\0b\xff\0"] {
            let mut payload = (-0x0102_0304_i32)
                .to_ne_bytes()
                .to_vec();
            payload.extend_from_slice(data);
            assert_eq!(
                ReadData::decode(&payload),
                Ok(ReadData {
                    stream: -0x0102_0304,
                    data
                })
            );
        }
    }

    /// `file.c:673-674` rejects headers shorter than four bytes; `file.c:681` preserves the raw tail.
    #[test]
    fn decode_write_data_requires_stream_and_preserves_raw_bytes() {
        assert_eq!(WriteData::decode(&[0; 3]), Err(PayloadError::Size));
        assert_eq!(WriteData::decode(b""), Err(PayloadError::Size));
        for data in [b"".as_slice(), b"a\0b\xff\0"] {
            let mut payload = (-0x0102_0304_i32)
                .to_ne_bytes()
                .to_vec();
            payload.extend_from_slice(data);
            assert_eq!(
                WriteData::decode(&payload),
                Ok(WriteData {
                    stream: -0x0102_0304,
                    data
                })
            );
        }
    }

    /// `file.c:917-918` rejects every read-done length other than eight bytes.
    #[test]
    fn decode_read_done_requires_exact_width() {
        for payload in [b"".as_slice(), &[0; 7], &[0; 9]] {
            assert_eq!(ReadDone::decode(payload), Err(PayloadError::Size));
        }
        let payload = [(-0x0102_0304_i32).to_ne_bytes(), 2_i32.to_ne_bytes()].concat();
        assert_eq!(
            ReadDone::decode(&payload),
            Ok(ReadDone {
                stream: -0x0102_0304,
                error: 2
            })
        );
    }

    /// `file.c:847-848` rejects every write-ready length other than eight bytes.
    #[test]
    fn decode_write_ready_requires_exact_width() {
        for payload in [b"".as_slice(), &[0; 7], &[0; 9]] {
            assert_eq!(WriteReady::decode(payload), Err(PayloadError::Size));
        }
        let payload = [(-0x0102_0304_i32).to_ne_bytes(), 2_i32.to_ne_bytes()].concat();
        assert_eq!(
            WriteReady::decode(&payload),
            Ok(WriteReady {
                stream: -0x0102_0304,
                error: 2
            })
        );
    }

    /// `file.c:692-693` rejects every write-close length other than four bytes.
    #[test]
    fn decode_write_close_requires_exact_width() {
        for payload in [b"".as_slice(), &[0; 3], &[0; 5]] {
            assert_eq!(WriteClose::decode(payload), Err(PayloadError::Size));
        }
        let payload = (-0x0102_0304_i32).to_ne_bytes();
        assert_eq!(
            WriteClose::decode(&payload),
            Ok(WriteClose {
                stream: -0x0102_0304
            })
        );
    }

    /// `file.c:829-830` rejects every read-cancel length other than four bytes.
    #[test]
    fn decode_read_cancel_requires_exact_width() {
        for payload in [b"".as_slice(), &[0; 3], &[0; 5]] {
            assert_eq!(ReadCancel::decode(payload), Err(PayloadError::Size));
        }
        let payload = (-0x0102_0304_i32).to_ne_bytes();
        assert_eq!(
            ReadCancel::decode(&payload),
            Ok(ReadCancel {
                stream: -0x0102_0304
            })
        );
    }

    /// `file.c:868-869` rejects every write-done length other than eight bytes.
    #[test]
    fn decode_write_done_requires_exact_width() {
        for payload in [b"".as_slice(), &[0; 7], &[0; 9]] {
            assert_eq!(WriteDone::decode(payload), Err(PayloadError::Size));
        }
        let payload = [(-0x0102_0304_i32).to_ne_bytes(), 2_i32.to_ne_bytes()].concat();
        assert_eq!(
            WriteDone::decode(&payload),
            Ok(WriteDone {
                stream: -0x0102_0304,
                error: 2
            })
        );
    }

    /// `file.c:852-856,877,924` treats zero as success and preserves nonzero errno values.
    #[test]
    fn results_preserve_wire_errno() {
        for error in [0, 2] {
            for result in [
                ReadDone {
                    stream: 7,
                    error,
                }
                .result(),
                WriteReady {
                    stream: 7,
                    error,
                }
                .result(),
                WriteDone {
                    stream: 7,
                    error,
                }
                .result(),
            ] {
                if error == 0 {
                    assert!(result.is_ok());
                } else {
                    assert_eq!(
                        result
                            .unwrap_err()
                            .raw_os_error(),
                        Some(2)
                    );
                }
            }
        }
    }

    /// `file.c:485-486,742-743` reserves one stream integer within each maximum-sized frame.
    #[test]
    fn maximum_data_length_reserves_the_stream_number() {
        assert_eq!(MAX_DATA_LEN, 16_364);
    }
}
