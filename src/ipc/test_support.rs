use super::{PeerMessage, PeerMessageHeader};
use crate::ipc::codec::WIRE_HEADER_LEN;
use crate::process::MessageType;

pub(super) fn peer_message(payload: Vec<u8>) -> PeerMessage {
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
