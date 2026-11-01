//! Encoded messages whose type and payload can only be paired by this protocol crate.

use crate::frame::MAX_PAYLOAD_LEN;
use crate::message_type::MessageType;

/// One message ready for transport; only this crate's message encoders can construct it.
///
/// # Examples
///
/// A transport frames an `Outgoing` by encoding a header for its type and payload length:
///
/// ```
/// use soma_tmux_ipc::frame::FrameHeader;
/// use soma_tmux_ipc::message::command::Command;
/// use soma_tmux_ipc::message_type::MessageType;
///
/// let message = Command::encode(&[b"list-sessions"]).unwrap();
/// assert!(message.fits());
///
/// let header = FrameHeader::outgoing(message.message_type(), 1).encode(
///     message
///         .payload()
///         .len(),
///     false,
/// );
/// let mut frame = header.to_vec();
/// frame.extend_from_slice(message.payload());
/// assert_eq!(frame.len(), 16 + 4 + b"list-sessions\0".len());
/// assert_eq!(message.message_type(), MessageType::MSG_COMMAND);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outgoing {
    message_type: MessageType,
    payload: Vec<u8>,
}

impl Outgoing {
    /// Pairs a type with its encoded payload; only message encoders in this crate call it.
    pub(crate) fn new(message_type: MessageType, payload: Vec<u8>) -> Self {
        Self {
            message_type,
            payload,
        }
    }

    /// The upstream message type selected by the encoder.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::lifecycle::Resize;
    /// use soma_tmux_ipc::message_type::MessageType;
    ///
    /// assert_eq!(
    ///     Resize
    ///         .encode()
    ///         .message_type(),
    ///     MessageType::MSG_RESIZE
    /// );
    /// ```
    pub fn message_type(&self) -> MessageType {
        self.message_type
    }

    /// The encoded payload, excluding the imsg frame header.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message::command::Command;
    /// use soma_tmux_ipc::message::lifecycle::Resize;
    ///
    /// assert!(
    ///     Resize
    ///         .encode()
    ///         .payload()
    ///         .is_empty()
    /// );
    /// let argc = 1_i32.to_ne_bytes();
    /// assert_eq!(
    ///     Command::encode(&[b"ls"])
    ///         .unwrap()
    ///         .payload(),
    ///     [&argc[..], b"ls\0"].concat()
    /// );
    /// ```
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Whether the payload fits one frame, as checked by upstream `imsg_compose`.
    ///
    /// # Examples
    ///
    /// A command can encode beyond one frame; the sender checks `fits` before sending it:
    ///
    /// ```
    /// use soma_tmux_ipc::frame::MAX_PAYLOAD_LEN;
    /// use soma_tmux_ipc::message::command::Command;
    ///
    /// let word = vec![b'x'; MAX_PAYLOAD_LEN];
    /// let message = Command::encode(&[&word]).unwrap();
    /// assert!(!message.fits());
    /// ```
    pub fn fits(&self) -> bool {
        self.payload
            .len()
            <= MAX_PAYLOAD_LEN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The inclusive imsg payload limit is 16,368 bytes; one more byte cannot fit a frame.
    #[test]
    fn fits_accepts_exactly_the_maximum_payload() {
        let message = Outgoing::new(MessageType::MSG_IDENTIFY_TERM, vec![0xff; 16_368]);
        assert_eq!(message.message_type(), MessageType::MSG_IDENTIFY_TERM);
        assert_eq!(message.payload(), vec![0xff; 16_368]);
        assert!(message.fits());
        assert!(!Outgoing::new(MessageType::MSG_IDENTIFY_TERM, vec![0; 16_369]).fits());
    }
}
