use std::os::fd::{AsRawFd, OwnedFd};

use bstr::BString;

use crate::command::cmd::{cmd_pack_argv, cmd_unpack_argv};
use crate::error::{Error, IpcError, Result};
use crate::ipc::codec::MAX_IMSGSIZE;
use crate::ipc::owned::PeerMessage;
use crate::platform::bytes::c_string_bytes;
use crate::runtime::witness::Descriptor;

const COMMAND_HEADER_LEN: usize = size_of::<i32>();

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

    pub(crate) fn decode(message: &PeerMessage) -> Result<Self> {
        let payload = message.payload();
        if payload.len() < COMMAND_HEADER_LEN {
            return Err(IpcError::CommandPayloadInvalid.into());
        }
        let argc = i32::from_ne_bytes(
            payload[..COMMAND_HEADER_LEN]
                .try_into()
                .expect("command header length changed after validation"),
        );
        let packed_arguments = &payload[COMMAND_HEADER_LEN..];
        if !packed_arguments.is_empty() && packed_arguments.last() != Some(&0) {
            return Err(IpcError::CommandPayloadInvalid.into());
        }
        let arguments = cmd_unpack_argv(packed_arguments, argc)
            .map_err(|_| Error::from(IpcError::CommandArgumentsInvalid))?;
        Ok(Self {
            arguments,
        })
    }

    pub(crate) fn encode(&self) -> Result<Vec<u8>> {
        if self
            .arguments
            .iter()
            .any(|argument| argument.contains(&0))
        {
            return Err(IpcError::CommandArgumentNul.into());
        }
        let packed_arguments = cmd_pack_argv(&self.arguments);
        if packed_arguments.len() > MAX_IMSGSIZE as usize - COMMAND_HEADER_LEN {
            return Err(IpcError::CommandTooLong.into());
        }
        let argc = i32::try_from(
            self.arguments
                .len(),
        )
        .map_err(|_| Error::from(IpcError::CommandTooLong))?;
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
    pub(crate) fn identify_string(&self) -> Result<BString> {
        let payload = self.payload();
        if payload.is_empty() || payload.last() != Some(&0) {
            return Err(IpcError::ClientMessageInvalid.into());
        }
        Ok(BString::from(c_string_bytes(payload)))
    }

    pub(crate) fn identify_i32(&self) -> Result<i32> {
        let bytes = self
            .payload()
            .try_into()
            .map_err(|_| Error::from(IpcError::ClientMessageInvalid))?;
        Ok(i32::from_ne_bytes(bytes))
    }

    pub(crate) fn identify_u64(&self) -> Result<u64> {
        let bytes = self
            .payload()
            .try_into()
            .map_err(|_| Error::from(IpcError::ClientMessageInvalid))?;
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
    use crate::error::{Code, Message};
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

    /// Given malformed protocol inputs, when decoded or encoded, then failure text stays fixed.
    #[test]
    fn messages() {
        assert_eq!(
            peer_message(Vec::new())
                .identify_string()
                .unwrap_err()
                .message(),
            b"invalid client message"
        );
        assert_eq!(
            CommandMessage::decode(&peer_message(Vec::new()))
                .unwrap_err()
                .message(),
            b"invalid command message payload"
        );
        let mut payload = 2_i32
            .to_ne_bytes()
            .to_vec();
        payload.extend_from_slice(b"one\0");
        assert_eq!(
            CommandMessage::decode(&peer_message(payload))
                .unwrap_err()
                .message(),
            b"invalid command message arguments"
        );
        assert_eq!(
            cmd_unpack_argv(b"", -1)
                .unwrap_err()
                .message(),
            b"invalid command argument vector"
        );
        assert_eq!(
            CommandMessage::new(vec![BString::from(b"nul\0byte")])
                .encode()
                .unwrap_err()
                .message(),
            b"command argument contains NUL"
        );
        assert_eq!(
            CommandMessage::new(vec![BString::from(vec![b'x'; MAX_IMSGSIZE as usize])])
                .encode()
                .unwrap_err()
                .message(),
            b"command message is too long"
        );
    }

    #[test]
    fn raw_identify_strings() {
        let message = peer_message(b"term-\xff\0tail\0".to_vec());

        assert_eq!(
            message
                .identify_string()
                .unwrap(),
            b"term-\xff"
        );
    }

    #[test]
    fn identify_lengths_rejected() {
        for payload in [Vec::new(), b"screen-256color".to_vec()] {
            let error = peer_message(payload)
                .identify_string()
                .unwrap_err();
            assert!(matches!(error.code(), Code::Ipc(IpcError::ClientMessageInvalid)));
        }
        let error = peer_message(vec![0; 3])
            .identify_i32()
            .unwrap_err();
        assert!(matches!(error.code(), Code::Ipc(IpcError::ClientMessageInvalid)));
        let error = peer_message(vec![0; 7])
            .identify_u64()
            .unwrap_err();
        assert!(matches!(error.code(), Code::Ipc(IpcError::ClientMessageInvalid)));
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
    fn decode_boundaries_preserved() {
        let error = CommandMessage::decode(&peer_message(vec![0; COMMAND_HEADER_LEN - 1])).unwrap_err();
        assert!(matches!(error.code(), Code::Ipc(IpcError::CommandPayloadInvalid)));

        let mut unterminated = 1_i32
            .to_ne_bytes()
            .to_vec();
        unterminated.extend_from_slice(b"argument");
        let error = CommandMessage::decode(&peer_message(unterminated)).unwrap_err();
        assert!(matches!(error.code(), Code::Ipc(IpcError::CommandPayloadInvalid)));

        let mut too_few = 2_i32
            .to_ne_bytes()
            .to_vec();
        too_few.extend_from_slice(b"only-one\0");
        let error = CommandMessage::decode(&peer_message(too_few)).unwrap_err();
        assert!(matches!(error.code(), Code::Ipc(IpcError::CommandArgumentsInvalid)));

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
    fn payload_limit_preserved() {
        let accepted = CommandMessage::new(vec![BString::from(vec![b'x'; MAX_IMSGSIZE as usize - 5])]);
        assert_eq!(
            accepted
                .encode()
                .unwrap()
                .len(),
            MAX_IMSGSIZE as usize
        );

        let rejected = CommandMessage::new(vec![BString::from(vec![b'x'; MAX_IMSGSIZE as usize - 4])]);
        let error = rejected
            .encode()
            .unwrap_err();
        assert!(matches!(error.code(), Code::Ipc(IpcError::CommandTooLong)));
    }
}
