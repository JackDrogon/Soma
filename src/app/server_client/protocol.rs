use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct CommandMessageHeader {
    pub argc: i32,
}

/// Take the descriptor an identification message carried, into the slot that
/// owns it until identification finishes.
///
/// Upstream lets the last message win, and a repeated or descriptor-less
/// message stays accepted here for the same reason: rejecting it would turn a
/// malformed client into a protocol error upstream does not raise. What is not
/// kept is what upstream leaks -- the descriptor being replaced is this
/// client's, and once the slot no longer names it nothing else could close it.
///
/// Returns the raw number for the log line, which is upstream's own
/// diagnostic and may be -1 when no descriptor came with the message.
pub(super) fn server_client_receive_descriptor(
    slot: &mut Option<Descriptor<OwnedFd>>,
    message: &mut PeerMessage,
) -> i32 {
    let received = message.take_descriptor();
    let fd = received
        .as_ref()
        .map_or(-1, |received| received.as_raw_fd());
    *slot = received;
    fd
}

pub(super) fn server_client_identified_string(message: &PeerMessage) -> Option<BString> {
    let payload = message.payload();
    if payload.is_empty() || payload.last() != Some(&0) {
        return None;
    }
    Some(BString::from(c_string_bytes(payload)))
}

pub(super) fn server_client_identified_i32(message: &PeerMessage) -> Option<i32> {
    let bytes = message
        .payload()
        .try_into()
        .ok()?;
    Some(i32::from_ne_bytes(bytes))
}

pub(super) fn server_client_identified_u64(message: &PeerMessage) -> Option<u64> {
    let bytes = message
        .payload()
        .try_into()
        .ok()?;
    Some(u64::from_ne_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::codec::WIRE_HEADER_LEN;
    use crate::ipc::owned::PeerMessageHeader;

    #[test]
    fn identify_strings_keep_raw_bytes_and_end_at_the_first_nul() {
        let message = PeerMessage::from_parts(
            PeerMessageHeader {
                message_type: MessageType::MSG_IDENTIFY_TERM.0,
                encoded_len: WIRE_HEADER_LEN as u32 + 12,
                peer_id: 0,
                process_id: 0,
            },
            b"term-\xff\0tail\0".to_vec(),
            None,
        );

        let identified =
            server_client_identified_string(&message).expect("terminated identify payload was rejected");
        drop(message);

        assert_eq!(identified, b"term-\xff");
    }

    #[test]
    fn identify_strings_reject_empty_and_unterminated_payloads() {
        for payload in [Vec::new(), b"screen-256color".to_vec()] {
            let message = PeerMessage::from_parts(
                PeerMessageHeader {
                    message_type: MessageType::MSG_IDENTIFY_TERM.0,
                    encoded_len: WIRE_HEADER_LEN as u32 + payload.len() as u32,
                    peer_id: 0,
                    process_id: 0,
                },
                payload,
                None,
            );
            assert!(server_client_identified_string(&message).is_none());
        }
    }
}
