//! Encoded messages whose type and payload can only be paired by this protocol crate.

use crate::{MAX_PAYLOAD_LEN, MessageType};

/// One message ready for transport; only this crate's message encoders can construct it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outgoing {
    message_type: MessageType,
    payload: Vec<u8>,
}

impl Outgoing {
    pub(crate) fn new(message_type: MessageType, payload: Vec<u8>) -> Self {
        Self {
            message_type,
            payload,
        }
    }

    /// The upstream message type selected by the encoder.
    pub fn message_type(&self) -> MessageType {
        self.message_type
    }

    /// The encoded payload, excluding the imsg frame header.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Whether the payload fits one frame, as checked by upstream `imsg_compose`.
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
