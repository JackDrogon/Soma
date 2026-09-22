use std::io::{ErrorKind, Read};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use super::codec::{
    CodecConfigurationError, DecodeErrorKind, EncodeErrorKind, PeerMessageCodec,
    ReceivedDescriptors, WIRE_HEADER_LEN,
};
use super::imsg::{IMSG_FD_MARK, MAX_IMSGSIZE};
use super::owned::{PeerMessage, PeerMessageHeader};
use crate::runtime::witness::{Descriptor, live_counts};

fn header(encoded_len: u32) -> PeerMessageHeader {
    PeerMessageHeader {
        message_type: 0x0102_0304,
        encoded_len,
        peer_id: 0x1122_3308,
        process_id: 0xa1b2_c3d4,
    }
}

fn message(payload: &[u8], descriptor: Option<Descriptor<OwnedFd>>) -> PeerMessage {
    PeerMessage::try_copy(header(0xfeed_beef), payload, descriptor)
        .expect("test message allocation failed")
}

/// A descriptor acquired the way a received one is, together with its peer so
/// that a claimed close can be checked against a real EOF.
fn owned_descriptor() -> (Descriptor<OwnedFd>, UnixStream) {
    let (owned, peer) = UnixStream::pair().expect("failed to create descriptor pair");
    peer.set_nonblocking(true)
        .expect("failed to make descriptor peer nonblocking");
    (Descriptor::owned(OwnedFd::from(owned)), peer)
}

/// Descriptors counted on this thread beyond `baseline`. Relative, so a test
/// never depends on what else the thread already holds.
fn counted_descriptors(baseline: usize) -> usize {
    live_counts().descriptors - baseline
}

fn assert_descriptor_open(peer: &mut UnixStream) {
    let mut byte = [0; 1];
    let error = peer
        .read(&mut byte)
        .expect_err("descriptor peer unexpectedly readable");
    assert_eq!(error.kind(), ErrorKind::WouldBlock);
}

fn assert_descriptor_closed(peer: &mut UnixStream) {
    let mut byte = [0; 1];
    peer.set_nonblocking(false)
        .expect("failed to make descriptor peer blocking");
    peer.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("failed to bound descriptor close observation");
    assert_eq!(
        peer.read(&mut byte).expect("descriptor peer read failed"),
        0
    );
}

fn wire_header(message_type: u32, wire_len: u32, peer_id: u32, process_id: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&message_type.to_ne_bytes());
    bytes.extend_from_slice(&wire_len.to_ne_bytes());
    bytes.extend_from_slice(&peer_id.to_ne_bytes());
    bytes.extend_from_slice(&process_id.to_ne_bytes());
    bytes
}

fn decode_one(
    codec: &mut PeerMessageCodec,
    bytes: &[u8],
    descriptors: &mut ReceivedDescriptors,
) -> PeerMessage {
    let progress = codec
        .decode(bytes, descriptors)
        .expect("frame decode failed");
    assert_eq!(progress.consumed(), bytes.len());
    progress.into_message().expect("frame remained partial")
}

fn try_enqueue(slot: &mut Option<PeerMessage>, message: PeerMessage) -> Result<(), PeerMessage> {
    if slot.is_some() {
        return Err(message);
    }
    *slot = Some(message);
    Ok(())
}

#[test]
fn codec_golden_frame_uses_existing_host_order_and_explicit_fields() {
    assert!(
        cfg!(target_endian = "little"),
        "the fixed baseline is little-endian"
    );
    let codec = PeerMessageCodec::default();
    let frame = codec
        .encode(message(b"data", None))
        .expect("frame encode failed");

    assert_eq!(
        frame.bytes(),
        [
            0x04, 0x03, 0x02, 0x01, // type
            0x14, 0x00, 0x00, 0x00, // total length, without the caller's stale value
            0x08, 0x33, 0x22, 0x11, // peer id and protocol version byte
            0xd4, 0xc3, 0xb2, 0xa1, // process id
            b'd', b'a', b't', b'a',
        ]
    );
    assert!(frame.descriptor_for_next_write().is_none());
}

#[test]
fn codec_fd_mark_and_partial_write_own_the_descriptor_exactly_once() {
    let codec = PeerMessageCodec::default();
    let (descriptor, mut peer) = owned_descriptor();
    let raw_fd = descriptor.as_raw_fd();
    let mut frame = codec
        .encode(message(b"x", Some(descriptor)))
        .expect("frame encode failed");

    assert_eq!(&frame.bytes()[4..8], &(17_u32 | IMSG_FD_MARK).to_ne_bytes());
    assert_eq!(
        frame
            .descriptor_for_next_write()
            .expect("descriptor mark lost its descriptor")
            .as_raw_fd(),
        raw_fd
    );
    frame.advance(0).expect("zero progress was rejected");
    assert_descriptor_open(&mut peer);
    frame.advance(1).expect("valid progress was rejected");
    assert!(frame.descriptor_for_next_write().is_none());
    assert_descriptor_closed(&mut peer);
    frame
        .advance(frame.remaining_bytes().len())
        .expect("remaining frame was rejected");
    assert!(frame.is_complete());
    assert!(frame.advance(1).is_err());
}

#[test]
fn codec_decodes_zero_body_and_preserves_peer_fields() {
    let mut codec = PeerMessageCodec::default();
    let bytes = wire_header(41, WIRE_HEADER_LEN as u32, 0x4455_6608, u32::MAX);
    let mut descriptors = ReceivedDescriptors::new([], false);
    let decoded = decode_one(&mut codec, &bytes, &mut descriptors);

    assert_eq!(
        decoded.header(),
        PeerMessageHeader {
            message_type: 41,
            encoded_len: WIRE_HEADER_LEN as u32,
            peer_id: 0x4455_6608,
            process_id: u32::MAX,
        }
    );
    assert!(decoded.payload().is_empty());
    assert!(decoded.descriptor().is_none());
}

#[test]
fn codec_decodes_every_single_split_point_without_buffering_following_bytes() {
    let encoded = PeerMessageCodec::default()
        .encode(message(b"split-frame", None))
        .expect("frame encode failed")
        .bytes()
        .to_vec();

    for split in 0..=encoded.len() {
        let mut codec = PeerMessageCodec::default();
        let mut first_descriptors = ReceivedDescriptors::new([], false);
        let first = codec
            .decode(&encoded[..split], &mut first_descriptors)
            .expect("first split decode failed");
        assert_eq!(first.consumed(), split, "split {split}");

        let decoded = if let Some(message) = first.into_message() {
            assert_eq!(split, encoded.len());
            message
        } else {
            let mut second_descriptors = ReceivedDescriptors::new([], false);
            decode_one(&mut codec, &encoded[split..], &mut second_descriptors)
        };
        assert_eq!(decoded.header().message_type, header(0).message_type);
        assert_eq!(decoded.header().encoded_len as usize, encoded.len());
        assert_eq!(decoded.header().peer_id, header(0).peer_id);
        assert_eq!(decoded.header().process_id, header(0).process_id);
        assert_eq!(decoded.payload(), b"split-frame");
    }

    let mut codec = PeerMessageCodec::default();
    let mut with_tail = encoded.clone();
    with_tail.extend_from_slice(b"caller-retains-this");
    let mut descriptors = ReceivedDescriptors::new([], false);
    let progress = codec
        .decode(&with_tail, &mut descriptors)
        .expect("frame with tail failed");
    assert_eq!(progress.consumed(), encoded.len());
    assert_eq!(progress.into_message().unwrap().payload(), b"split-frame");
    assert_eq!(&with_tail[encoded.len()..], b"caller-retains-this");
}

#[test]
fn codec_matches_recv_chunk_descriptor_binding_across_adjacent_frames() {
    let first = PeerMessageCodec::default()
        .encode(message(b"first", None))
        .unwrap()
        .bytes()
        .to_vec();
    let (descriptor, _peer) = owned_descriptor();
    let raw_fd = descriptor.as_raw_fd();
    let second = PeerMessageCodec::default()
        .encode(message(b"second", Some(descriptor)))
        .unwrap();
    let (second, _, descriptor) = second.into_parts();
    let mut chunk = first.clone();
    chunk.extend_from_slice(&second);
    let mut descriptors = ReceivedDescriptors::new([descriptor.unwrap()], false);
    let mut codec = PeerMessageCodec::default();

    let first_progress = codec.decode(&chunk, &mut descriptors).unwrap();
    assert_eq!(first_progress.consumed(), first.len());
    assert!(
        first_progress
            .into_message()
            .unwrap()
            .descriptor()
            .is_none()
    );
    assert!(descriptors.has_descriptor());

    let second_message = decode_one(&mut codec, &chunk[first.len()..], &mut descriptors);
    assert_eq!(second_message.payload(), b"second");
    assert_eq!(second_message.descriptor().unwrap().as_raw_fd(), raw_fd);
    assert!(!descriptors.has_descriptor());
}

#[test]
fn codec_matches_missing_extra_and_truncated_ancillary_baseline() {
    let marked = wire_header(7, WIRE_HEADER_LEN as u32 | IMSG_FD_MARK, 8, 9);

    let mut missing_codec = PeerMessageCodec::default();
    let mut missing = ReceivedDescriptors::new([], false);
    let decoded = decode_one(&mut missing_codec, &marked, &mut missing);
    assert!(decoded.descriptor().is_none());

    let (kept, _kept_peer) = owned_descriptor();
    let kept_raw = kept.as_raw_fd();
    let (extra, mut extra_peer) = owned_descriptor();
    let mut extras = ReceivedDescriptors::new([kept, extra], false);
    assert_descriptor_closed(&mut extra_peer);
    let decoded = decode_one(&mut PeerMessageCodec::default(), &marked, &mut extras);
    assert_eq!(decoded.descriptor().unwrap().as_raw_fd(), kept_raw);

    let (truncated_fd, _truncated_peer) = owned_descriptor();
    let truncated_raw = truncated_fd.as_raw_fd();
    let mut truncated = ReceivedDescriptors::new([truncated_fd], true);
    assert!(truncated.was_truncated());
    let decoded = decode_one(&mut PeerMessageCodec::default(), &marked, &mut truncated);
    assert_eq!(decoded.descriptor().unwrap().as_raw_fd(), truncated_raw);
}

#[test]
fn codec_drops_unbound_or_stale_descriptors() {
    let unmarked = wire_header(7, WIRE_HEADER_LEN as u32, 8, 9);
    let (unbound, mut unbound_peer) = owned_descriptor();
    let mut descriptors = ReceivedDescriptors::new([unbound], false);
    let decoded = decode_one(
        &mut PeerMessageCodec::default(),
        &unmarked,
        &mut descriptors,
    );
    assert!(decoded.descriptor().is_none());
    assert_descriptor_open(&mut unbound_peer);
    drop(descriptors);
    assert_descriptor_closed(&mut unbound_peer);

    let marked = wire_header(7, 20 | IMSG_FD_MARK, 8, 9);
    let (partial, mut partial_peer) = owned_descriptor();
    let mut descriptors = ReceivedDescriptors::new([partial], false);
    let mut codec = PeerMessageCodec::default();
    let progress = codec.decode(&marked, &mut descriptors).unwrap();
    assert!(progress.into_message().is_none());
    assert!(!descriptors.has_descriptor());
    assert_descriptor_open(&mut partial_peer);
    drop(codec);
    assert_descriptor_closed(&mut partial_peer);
}

#[test]
fn codec_drops_descriptor_received_before_a_complete_marked_header() {
    let marked = wire_header(7, WIRE_HEADER_LEN as u32 | IMSG_FD_MARK, 8, 9);
    let (early, mut early_peer) = owned_descriptor();
    let mut first_descriptors = ReceivedDescriptors::new([early], false);
    let mut codec = PeerMessageCodec::default();
    let first = codec.decode(&marked[..8], &mut first_descriptors).unwrap();
    assert_eq!(first.consumed(), 8);
    assert!(first.into_message().is_none());
    drop(first_descriptors);
    assert_descriptor_closed(&mut early_peer);

    let mut second_descriptors = ReceivedDescriptors::new([], false);
    let decoded = decode_one(&mut codec, &marked[8..], &mut second_descriptors);
    assert!(decoded.descriptor().is_none());
}

#[test]
fn codec_enforces_existing_maximum_and_rejects_only_malformed_lengths() {
    assert_eq!(MAX_IMSGSIZE, 16_384);
    assert_eq!(
        PeerMessageCodec::with_max_frame_len(15).unwrap_err(),
        CodecConfigurationError::InvalidMaximumFrameLength
    );
    assert_eq!(
        PeerMessageCodec::with_max_frame_len(IMSG_FD_MARK).unwrap_err(),
        CodecConfigurationError::InvalidMaximumFrameLength
    );

    let maximum_payload = vec![0x5a; MAX_IMSGSIZE as usize - WIRE_HEADER_LEN];
    let codec = PeerMessageCodec::default();
    assert_eq!(
        codec
            .encode(message(&maximum_payload, None))
            .unwrap()
            .bytes()
            .len(),
        MAX_IMSGSIZE as usize
    );
    let oversized = codec
        .encode(message(
            &[0; MAX_IMSGSIZE as usize - WIRE_HEADER_LEN + 1],
            None,
        ))
        .unwrap_err();
    assert_eq!(oversized.kind(), EncodeErrorKind::FrameTooLarge);
    assert_eq!(
        oversized.into_message().payload().len(),
        MAX_IMSGSIZE as usize - WIRE_HEADER_LEN + 1
    );

    for wire_len in [0, (WIRE_HEADER_LEN - 1) as u32, MAX_IMSGSIZE as u32 + 1] {
        let bytes = wire_header(1, wire_len, 8, 2);
        let mut codec = PeerMessageCodec::default();
        let mut descriptors = ReceivedDescriptors::new([], false);
        let error = codec.decode(&bytes, &mut descriptors).unwrap_err();
        assert_eq!(error.kind(), DecodeErrorKind::MalformedLength);
        assert_eq!(error.consumed(), WIRE_HEADER_LEN);
    }
}

#[test]
fn codec_allocation_failures_preserve_unconsumed_data_and_owned_values() {
    let bytes = {
        let mut bytes = wire_header(1, 20 | IMSG_FD_MARK, 8, 2);
        bytes.extend_from_slice(b"body");
        bytes
    };
    let (descriptor, mut peer) = owned_descriptor();
    let mut descriptors = ReceivedDescriptors::new([descriptor], false);
    let mut codec = PeerMessageCodec::default();
    let error = codec
        .decode_with_reserve(&bytes, &mut descriptors, |_, _| Err(()))
        .unwrap_err();
    assert_eq!(error.kind(), DecodeErrorKind::StorageUnavailable);
    assert_eq!(error.consumed(), WIRE_HEADER_LEN);
    assert_eq!(&bytes[error.consumed()..], b"body");
    assert!(descriptors.has_descriptor());
    drop(descriptors);
    assert_descriptor_closed(&mut peer);

    let (descriptor, mut peer) = owned_descriptor();
    let raw_fd = descriptor.as_raw_fd();
    let error = PeerMessageCodec::default()
        .encode_with_reserve(message(b"body", Some(descriptor)), |_, _| Err(()))
        .unwrap_err();
    assert_eq!(error.kind(), EncodeErrorKind::StorageUnavailable);
    let returned = error.into_message();
    assert_eq!(returned.payload(), b"body");
    assert_eq!(returned.descriptor().unwrap().as_raw_fd(), raw_fd);
    drop(returned);
    assert_descriptor_closed(&mut peer);
}

#[test]
fn codec_malformed_frame_reclaims_ancillary_and_queue_full_returns_owned_frame() {
    let malformed = wire_header(1, 1 | IMSG_FD_MARK, 8, 2);
    let (descriptor, mut peer) = owned_descriptor();
    let mut descriptors = ReceivedDescriptors::new([descriptor], false);
    let error = PeerMessageCodec::default()
        .decode(&malformed, &mut descriptors)
        .unwrap_err();
    assert_eq!(error.kind(), DecodeErrorKind::MalformedLength);
    drop(descriptors);
    assert_descriptor_closed(&mut peer);

    let marked = wire_header(1, WIRE_HEADER_LEN as u32 | IMSG_FD_MARK, 8, 2);
    let (descriptor, mut peer) = owned_descriptor();
    let raw_fd = descriptor.as_raw_fd();
    let mut descriptors = ReceivedDescriptors::new([descriptor], false);
    let decoded = decode_one(&mut PeerMessageCodec::default(), &marked, &mut descriptors);
    let mut occupied = Some(message(b"occupied", None));
    let returned = try_enqueue(&mut occupied, decoded).unwrap_err();
    assert_eq!(returned.header().message_type, 1);
    assert!(returned.payload().is_empty());
    assert_eq!(returned.descriptor().unwrap().as_raw_fd(), raw_fd);
    assert_descriptor_open(&mut peer);
    drop(returned);
    assert_descriptor_closed(&mut peer);
    drop(occupied);
}

#[test]
fn codec_counts_a_passed_descriptor_once_until_the_write_that_closes_it() {
    let baseline = live_counts().descriptors;
    let (descriptor, mut peer) = owned_descriptor();
    assert_eq!(counted_descriptors(baseline), 1, "acquiring one counts one");

    // The descriptor moves into the message and then into the encoded frame.
    // Moving is not duplicating, so the count must not change either way.
    let mut frame = PeerMessageCodec::default()
        .encode(message(b"x", Some(descriptor)))
        .expect("frame encode failed");
    assert_eq!(counted_descriptors(baseline), 1, "encoding recounted it");

    frame.advance(0).expect("zero progress was rejected");
    assert_eq!(
        counted_descriptors(baseline),
        1,
        "a write that made no progress still owns the descriptor"
    );
    assert_descriptor_open(&mut peer);

    frame.advance(1).expect("valid progress was rejected");
    assert_eq!(counted_descriptors(baseline), 0);
    assert_descriptor_closed(&mut peer);
}

#[test]
fn codec_keeps_counting_a_passed_descriptor_a_failure_hands_back() {
    let encode_baseline = live_counts().descriptors;
    let (descriptor, mut encode_peer) = owned_descriptor();
    let returned = PeerMessageCodec::default()
        .encode_with_reserve(message(b"body", Some(descriptor)), |_, _| Err(()))
        .unwrap_err()
        .into_message();
    assert_eq!(
        counted_descriptors(encode_baseline),
        1,
        "a message returned for retry still owns its descriptor"
    );
    assert_descriptor_open(&mut encode_peer);
    drop(returned);
    assert_eq!(counted_descriptors(encode_baseline), 0);
    assert_descriptor_closed(&mut encode_peer);

    let decode_baseline = live_counts().descriptors;
    let (descriptor, mut decode_peer) = owned_descriptor();
    let mut descriptors = ReceivedDescriptors::new([descriptor], false);
    let mut bytes = wire_header(1, 20 | IMSG_FD_MARK, 8, 2);
    bytes.extend_from_slice(b"body");
    let error = PeerMessageCodec::default()
        .decode_with_reserve(&bytes, &mut descriptors, |_, _| Err(()))
        .unwrap_err();
    assert_eq!(error.kind(), DecodeErrorKind::StorageUnavailable);
    assert_eq!(
        counted_descriptors(decode_baseline),
        1,
        "a frame that never formed left its descriptor with the receiver"
    );
    assert_descriptor_open(&mut decode_peer);
    drop(descriptors);
    assert_eq!(counted_descriptors(decode_baseline), 0);
    assert_descriptor_closed(&mut decode_peer);
}

/// Payload counted on this thread beyond `baseline`, as bytes and the storage
/// behind them.
fn counted_payload(baseline: (usize, usize)) -> (usize, usize) {
    let now = live_counts();
    (
        now.payload_bytes - baseline.0,
        now.payload_storage - baseline.1,
    )
}

fn payload_baseline() -> (usize, usize) {
    let counts = live_counts();
    (counts.payload_bytes, counts.payload_storage)
}

/// An encoded frame is owned by the writing task alone -- the message it came
/// from is gone -- so the frame has to answer for its own bytes until the last
/// one reaches the peer.
#[test]
fn codec_counts_an_encoded_frame_until_the_write_that_finishes_it() {
    let baseline = payload_baseline();
    let mut frame = PeerMessageCodec::default()
        .encode(message(b"payload!", None))
        .expect("frame encode failed");
    let frame_len = WIRE_HEADER_LEN + 8;
    assert_eq!(counted_payload(baseline), (frame_len, frame_len));

    frame.advance(6).expect("valid progress was rejected");
    assert_eq!(
        counted_payload(baseline),
        (frame_len - 6, frame_len),
        "a partial write must shorten the payload, not the frame allocation"
    );

    frame.advance(frame_len - 6).expect("tail was rejected");
    assert!(frame.is_complete());
    assert_eq!(counted_payload(baseline), (0, frame_len));

    drop(frame);
    assert_eq!(counted_payload(baseline), (0, 0));
}

/// A body split across reads lives in the codec, which no owner walk reaches.
/// It has to keep counting while it fills, and stop counting the moment the
/// bytes leave with the message.
#[test]
fn codec_counts_a_partial_body_while_it_fills_and_releases_it_to_the_message() {
    let baseline = payload_baseline();
    let mut codec = PeerMessageCodec::default();
    let mut descriptors = ReceivedDescriptors::new([], false);
    let mut frame = wire_header(3, (WIRE_HEADER_LEN + 10) as u32, 8, 4);
    frame.extend_from_slice(b"0123456789");

    let split = WIRE_HEADER_LEN + 4;
    let progress = codec
        .decode(&frame[..split], &mut descriptors)
        .expect("partial decode failed");
    assert_eq!(progress.consumed(), split);
    assert!(progress.into_message().is_none());
    assert_eq!(
        counted_payload(baseline),
        (4, 10),
        "a partial body counts what it holds over the allocation it reserved"
    );

    let decoded = decode_one(&mut codec, &frame[split..], &mut descriptors);
    assert_eq!(decoded.payload(), b"0123456789");
    assert_eq!(
        counted_payload(baseline),
        (0, 0),
        "the assembled bytes left with the message, so the codec stopped counting"
    );
    drop(decoded);
}

/// Storage the decoder reserved for a body it never received is still a real
/// allocation, and a codec dropped mid-frame is where it goes.
#[test]
fn codec_releases_a_partial_body_abandoned_with_the_codec() {
    let imbalances = live_counts().imbalances;
    let baseline = payload_baseline();
    let mut codec = PeerMessageCodec::default();
    let mut descriptors = ReceivedDescriptors::new([], false);
    let mut frame = wire_header(3, (WIRE_HEADER_LEN + 12) as u32, 8, 4);
    frame.extend_from_slice(b"half");
    codec
        .decode(&frame, &mut descriptors)
        .expect("partial decode failed");
    assert_eq!(counted_payload(baseline), (4, 12));

    drop(codec);
    assert_eq!(counted_payload(baseline), (0, 0));
    assert_eq!(live_counts().imbalances, imbalances);
}

#[test]
fn codec_counts_surplus_and_decoded_descriptors_until_each_is_really_closed() {
    let marked = wire_header(7, WIRE_HEADER_LEN as u32 | IMSG_FD_MARK, 8, 9);
    let baseline = live_counts().descriptors;
    let (kept, mut kept_peer) = owned_descriptor();
    let (surplus, mut surplus_peer) = owned_descriptor();
    assert_eq!(counted_descriptors(baseline), 2);

    // A frame binds at most one descriptor, so the surplus is closed on the
    // spot -- and it was counted right up to that close.
    let mut descriptors = ReceivedDescriptors::new([kept, surplus], false);
    assert_eq!(counted_descriptors(baseline), 1);
    assert_descriptor_closed(&mut surplus_peer);

    let decoded = decode_one(&mut PeerMessageCodec::default(), &marked, &mut descriptors);
    drop(descriptors);
    assert_eq!(
        counted_descriptors(baseline),
        1,
        "the decoded message is the owner now, and it outlived the receiver"
    );
    assert_descriptor_open(&mut kept_peer);

    drop(decoded);
    assert_eq!(counted_descriptors(baseline), 0);
    assert_descriptor_closed(&mut kept_peer);
}
