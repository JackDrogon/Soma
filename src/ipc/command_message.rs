use bstr::BString;

use super::PeerMessage;
use crate::ipc::codec::MAX_IMSGSIZE;
use crate::kernel::error::{Error, IpcError, Result};
use crate::platform::log::log_argv_bytes;

const COMMAND_HEADER_LEN: usize = size_of::<i32>();

/// Owned command argv corresponding to tmux's `struct msg_command` and packed trailing arguments.
/// Words retain raw bytes; NUL and payload-size validation happens when encoding for a peer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandMessage {
    arguments: Vec<BString>,
}

impl CommandMessage {
    /// Takes raw argument words without validating NULs or wire limits until encoding.
    pub fn new(arguments: Vec<BString>) -> Self {
        Self {
            arguments,
        }
    }

    /// Decodes the native-endian argument count and packed argv without consuming the peer message.
    /// Short headers or unterminated payloads are invalid payload errors; bad counts or missing
    /// arguments are argument errors. Extra packed arguments are ignored by the argv decoder.
    pub fn decode(message: &PeerMessage) -> Result<Self> {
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

    /// Builds a native-endian count followed by NUL-terminated words, logging via the argv packer.
    /// Rejects embedded NUL before excessive payload length or an unrepresentable argument count.
    /// The outer imsg header is not included in this payload's size check.
    pub fn encode(&self) -> Result<Vec<u8>> {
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

    /// Borrows the original words in argv order; no C-string truncation or decoding is applied.
    pub fn arguments(&self) -> &[BString] {
        &self.arguments
    }
}

/// Packs command words as adjacent NUL-terminated byte strings.
fn cmd_pack_argv(words: &[BString]) -> Vec<u8> {
    log_argv_bytes(
        words
            .iter()
            .map(|word| word.as_slice()),
        c"cmd_pack_argv",
    );
    let length = words
        .iter()
        .map(|word| word.len() + 1)
        .sum();
    let mut packed = Vec::with_capacity(length);
    for word in words {
        packed.extend_from_slice(word);
        packed.push(0);
    }
    packed
}

/// Unpacks `argc` NUL-separated command words without manufacturing a C argv.
/// A zero count ignores the buffer; other counts must be in 1..=1000 and have
/// at least that many words. Bytes after the requested words are ignored.
fn cmd_unpack_argv(buffer: &[u8], argc: i32) -> Result<Vec<BString>> {
    if argc == 0 {
        return Ok(Vec::new());
    }
    if !(0..=1000).contains(&argc) {
        return Err(IpcError::CommandArgvInvalid.into());
    }

    let mut rest: &[u8] = buffer;
    let mut words = Vec::with_capacity(argc as usize);
    for _ in 0..argc {
        if rest.is_empty() {
            return Err(IpcError::CommandArgvInvalid.into());
        }
        let terminator = rest
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(rest.len() - 1);
        words.push(BString::from(&rest[..terminator]));
        rest = &rest[terminator + 1..];
    }
    log_argv_bytes(
        words
            .iter()
            .map(|word| word.as_slice()),
        c"cmd_unpack_argv",
    );
    Ok(words)
}

#[cfg(test)]
mod tests {
    use std::ffi::CStr;

    use super::*;
    use crate::ipc::test_support::peer_message;
    use crate::kernel::error::{Code, Message};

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

    fn round_trip(words: &[&CStr], asked: i32) -> Result<Vec<BString>> {
        let words: Vec<BString> = words
            .iter()
            .map(|word| BString::from(word.to_bytes()))
            .collect();
        let packed = cmd_pack_argv(&words);
        cmd_unpack_argv(&packed, asked)
    }

    #[test]
    fn argv_packing_round_trip() {
        let words = [c"a", c"", c"b c", c"\xe9\xff"];
        let expected: Vec<BString> = words
            .iter()
            .map(|word| BString::from(word.to_bytes()))
            .collect();
        assert_eq!(round_trip(&words, 4).unwrap(), expected);
        // More words asked for than the buffer holds, or a count out of range.
        for count in [5, -1, 1001] {
            let error = round_trip(&words, count).unwrap_err();
            assert!(matches!(error.code(), Code::Ipc(IpcError::CommandArgvInvalid)));
        }
        assert!(
            round_trip(&words, 0)
                .unwrap()
                .is_empty()
        );

        // Unpacking ends the buffer with NUL itself, so the last word stops
        // there.
        let unpacked = cmd_unpack_argv(b"ab\0cd", 2).unwrap();
        assert_eq!(unpacked, [BString::from(b"ab"), BString::from(b"c")]);
    }
}
