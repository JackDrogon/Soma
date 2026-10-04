use std::os::fd::{AsRawFd, OwnedFd};

use bstr::BString;

use crate::command::cmd::{CommandArgvError, cmd_pack_argv, cmd_unpack_argv};
use crate::ipc::codec::MAX_IMSGSIZE;
use crate::ipc::owned::PeerMessage;
use crate::platform::bytes::c_string_bytes;
use crate::runtime::witness::Descriptor;

const COMMAND_HEADER_LEN: usize = size_of::<i32>();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InvalidClientMessage;

impl std::fmt::Display for InvalidClientMessage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("invalid client message")
    }
}

impl std::error::Error for InvalidClientMessage {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommandMessageDecodeError {
    InvalidPayload,
    InvalidArguments(CommandArgvError),
}

impl std::fmt::Display for CommandMessageDecodeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidPayload => formatter.write_str("invalid command message payload"),
            Self::InvalidArguments(_) => formatter.write_str("invalid command message arguments"),
        }
    }
}

impl std::error::Error for CommandMessageDecodeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidPayload => None,
            Self::InvalidArguments(error) => Some(error),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommandMessageEncodeError {
    TooLong,
    EmbeddedNul,
}

impl std::fmt::Display for CommandMessageEncodeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLong => formatter.write_str("command message is too long"),
            Self::EmbeddedNul => formatter.write_str("command argument contains NUL"),
        }
    }
}

impl std::error::Error for CommandMessageEncodeError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommandMessage {
    arguments: Vec<BString>,
}

impl CommandMessage {
    pub(crate) fn new(arguments: Vec<BString>) -> Self {
        Self {
            arguments,
        }
    }

    pub(crate) fn decode(message: &PeerMessage) -> Result<Self, CommandMessageDecodeError> {
        let payload = message.payload();
        if payload.len() < COMMAND_HEADER_LEN {
            return Err(CommandMessageDecodeError::InvalidPayload);
        }
        let argc = i32::from_ne_bytes(
            payload[..COMMAND_HEADER_LEN]
                .try_into()
                .expect("command header length changed after validation"),
        );
        let packed_arguments = &payload[COMMAND_HEADER_LEN..];
        if !packed_arguments.is_empty() && packed_arguments.last() != Some(&0) {
            return Err(CommandMessageDecodeError::InvalidPayload);
        }
        let arguments =
            cmd_unpack_argv(packed_arguments, argc).map_err(CommandMessageDecodeError::InvalidArguments)?;
        Ok(Self {
            arguments,
        })
    }

    pub(crate) fn encode(&self) -> Result<Vec<u8>, CommandMessageEncodeError> {
        if self
            .arguments
            .iter()
            .any(|argument| argument.contains(&0))
        {
            return Err(CommandMessageEncodeError::EmbeddedNul);
        }
        let packed_arguments = cmd_pack_argv(&self.arguments);
        if packed_arguments.len() > MAX_IMSGSIZE as usize - COMMAND_HEADER_LEN {
            return Err(CommandMessageEncodeError::TooLong);
        }
        let argc = i32::try_from(
            self.arguments
                .len(),
        )
        .map_err(|_| CommandMessageEncodeError::TooLong)?;
        let mut payload = Vec::with_capacity(COMMAND_HEADER_LEN + packed_arguments.len());
        payload.extend_from_slice(&argc.to_ne_bytes());
        payload.extend_from_slice(&packed_arguments);
        Ok(payload)
    }

    pub(crate) fn arguments(&self) -> &[BString] {
        &self.arguments
    }
}

impl PeerMessage {
    pub(crate) fn identify_string(&self) -> Result<BString, InvalidClientMessage> {
        let payload = self.payload();
        if payload.is_empty() || payload.last() != Some(&0) {
            return Err(InvalidClientMessage);
        }
        Ok(BString::from(c_string_bytes(payload)))
    }

    pub(crate) fn identify_i32(&self) -> Result<i32, InvalidClientMessage> {
        let bytes = self
            .payload()
            .try_into()
            .map_err(|_| InvalidClientMessage)?;
        Ok(i32::from_ne_bytes(bytes))
    }

    pub(crate) fn identify_u64(&self) -> Result<u64, InvalidClientMessage> {
        let bytes = self
            .payload()
            .try_into()
            .map_err(|_| InvalidClientMessage)?;
        Ok(u64::from_ne_bytes(bytes))
    }

    /// Replaces the descriptor parked for identification. The displaced
    /// descriptor is dropped because no owner remains after the last message wins.
    pub(crate) fn receive_descriptor(&mut self, slot: &mut Option<Descriptor<OwnedFd>>) -> i32 {
        let received = self.take_descriptor();
        let fd = received
            .as_ref()
            .map_or(-1, |received| received.as_raw_fd());
        *slot = received;
        fd
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::codec::WIRE_HEADER_LEN;
    use crate::ipc::owned::PeerMessageHeader;
    use crate::process::proc::MessageType;

    fn peer_message(payload: Vec<u8>) -> PeerMessage {
        PeerMessage::from_parts(
            PeerMessageHeader {
                message_type: u32::from(MessageType::MSG_COMMAND),
                encoded_len: (WIRE_HEADER_LEN + payload.len()) as u32,
                peer_id: 0,
                process_id: 0,
            },
            payload,
            None,
        )
    }

    #[test]
    fn identify_strings_keep_raw_bytes_and_end_at_the_first_nul() {
        let message = peer_message(b"term-\xff\0tail\0".to_vec());

        assert_eq!(
            message
                .identify_string()
                .unwrap(),
            b"term-\xff"
        );
    }

    #[test]
    fn identify_payloads_reject_wrong_lengths() {
        for payload in [Vec::new(), b"screen-256color".to_vec()] {
            assert_eq!(peer_message(payload).identify_string(), Err(InvalidClientMessage));
        }
        assert_eq!(peer_message(vec![0; 3]).identify_i32(), Err(InvalidClientMessage));
        assert_eq!(peer_message(vec![0; 7]).identify_u64(), Err(InvalidClientMessage));
    }

    #[test]
    fn command_messages_round_trip_raw_arguments() {
        let expected = vec![BString::from(b"display-message"), BString::from(b"raw-\xff")];
        let payload = CommandMessage::new(expected.clone())
            .encode()
            .unwrap();
        let message = peer_message(payload);

        assert_eq!(
            CommandMessage::decode(&message)
                .unwrap()
                .arguments(),
            expected
        );
    }

    #[test]
    fn command_decode_keeps_original_validation_boundaries() {
        assert_eq!(
            CommandMessage::decode(&peer_message(vec![0; COMMAND_HEADER_LEN - 1])),
            Err(CommandMessageDecodeError::InvalidPayload)
        );

        let mut unterminated = 1_i32
            .to_ne_bytes()
            .to_vec();
        unterminated.extend_from_slice(b"argument");
        assert_eq!(
            CommandMessage::decode(&peer_message(unterminated)),
            Err(CommandMessageDecodeError::InvalidPayload)
        );

        let mut too_few = 2_i32
            .to_ne_bytes()
            .to_vec();
        too_few.extend_from_slice(b"only-one\0");
        assert_eq!(
            CommandMessage::decode(&peer_message(too_few)),
            Err(CommandMessageDecodeError::InvalidArguments(CommandArgvError))
        );

        let mut zero_ignores_arguments = 0_i32
            .to_ne_bytes()
            .to_vec();
        zero_ignores_arguments.extend_from_slice(b"ignored\0");
        assert!(
            CommandMessage::decode(&peer_message(zero_ignores_arguments))
                .unwrap()
                .arguments()
                .is_empty()
        );
    }

    #[test]
    fn command_encode_keeps_original_payload_limit() {
        let accepted = CommandMessage::new(vec![BString::from(vec![b'x'; MAX_IMSGSIZE as usize - 5])]);
        assert_eq!(
            accepted
                .encode()
                .unwrap()
                .len(),
            MAX_IMSGSIZE as usize
        );

        let rejected = CommandMessage::new(vec![BString::from(vec![b'x'; MAX_IMSGSIZE as usize - 4])]);
        assert_eq!(rejected.encode(), Err(CommandMessageEncodeError::TooLong));
    }
}
