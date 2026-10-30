use super::InputRequestKind;
use super::parser::InputRequest;
use std::collections::VecDeque;

/// Requests and captured replies owned by one parser, in terminal-observable order.
#[derive(Default)]
pub(crate) struct ReplyQueue {
    requests: VecDeque<(u64, InputRequest)>,
    next_sequence: u64,
    captured: Option<Vec<u8>>,
}

impl ReplyQueue {
    /// Whether a reply can be emitted without overtaking an outstanding request.
    pub(super) fn is_empty(&self) -> bool {
        self.requests
            .is_empty()
    }

    /// Number of outstanding terminal queries and queued replies, not captured bytes.
    pub(super) fn len(&self) -> usize {
        self.requests
            .len()
    }

    /// Oldest live sequence, or `None` when no request remains; sequences are parser-local.
    pub(super) fn front_sequence(&self) -> Option<u64> {
        self.requests
            .front()
            .map(|(sequence, _)| *sequence)
    }

    /// Resolves a still-outstanding sequence in the sorted queue; a retired ID is a caller error.
    fn index(&self, sequence: u64) -> usize {
        self.requests
            .binary_search_by_key(&sequence, |(sequence, _)| *sequence)
            .expect("input request missing from owner")
    }

    /// Borrows a live parser-local request without changing its position.
    ///
    /// # Panics
    /// Panics if the sequence has already been removed or belongs to another queue.
    pub(super) fn request(&self, sequence: u64) -> &InputRequest {
        &self.requests[self.index(sequence)].1
    }

    /// Borrows a live parser-local request for filling its reply or client-query metadata.
    ///
    /// # Panics
    /// Panics if the sequence has already been removed or belongs to another queue.
    pub(super) fn request_mut(&mut self, sequence: u64) -> &mut InputRequest {
        let index = self.index(sequence);
        &mut self.requests[index].1
    }

    /// Transfers an outstanding request out without changing the surviving requests' order.
    /// The caller must unlink any client-side request reference and handle its queued reply.
    pub(super) fn remove(&mut self, sequence: u64) -> InputRequest {
        let index = self.index(sequence);
        self.requests
            .remove(index)
            .expect("input request missing from owner")
            .1
    }

    /// Appends a newly timed request and allocates its monotonically increasing queue sequence.
    /// Timer arming and client-side registration remain the dispatcher's responsibility.
    pub(super) fn push(&mut self, request_type: InputRequestKind) -> u64 {
        let request = InputRequest::new(request_type);
        let sequence = self.next_sequence;
        self.next_sequence += 1;
        self.requests
            .push_back((sequence, request));
        sequence
    }

    /// Inspects a valid queue index, reporting its sequence, cutoff expiry and queued-reply kind.
    /// Does not remove the request or send its reply.
    pub(super) fn expiry(&self, index: usize, expired_before: u64) -> (u64, bool, bool) {
        let (sequence, request) = &self.requests[index];
        (*sequence, request.is_expired(expired_before), request.is_queued())
    }

    /// Appends bytes unchanged to the capture sink, returning whether it consumed the reply.
    /// When capture is disabled, the caller must route the bytes to their output destination.
    pub(super) fn capture_reply(&mut self, bytes: &[u8]) -> bool {
        let Some(captured) = &mut self.captured else {
            return false;
        };
        captured.extend_from_slice(bytes);
        true
    }
}

/// Other crates' tests capture replies too, so this sits outside `mod tests`.
#[cfg(any(test, feature = "test-support"))]
mod test_hooks {
    impl crate::emulator::test_support::input::ReplyCapture for super::ReplyQueue {
        fn capture(&mut self) {
            self.captured = Some(Vec::new());
        }

        fn take_replies(&mut self) -> Vec<u8> {
            match &mut self.captured {
                Some(captured) => std::mem::take(captured),
                None => Vec::new(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    mod expiry {
        use super::super::*;
        use crate::platform::get_timer;

        /// Given real creation times, when the cutoff advances past them, then each request expires independently.
        #[test]
        fn clock_cutoffs_expire_each_kind_without_changing_queue_order() {
            // Given
            let mut queue = ReplyQueue::default();
            let kinds = [
                InputRequestKind::INPUT_REQUEST_QUEUE,
                InputRequestKind::INPUT_REQUEST_PALETTE,
                InputRequestKind::INPUT_REQUEST_CLIPBOARD,
            ];
            for (index, kind) in kinds
                .into_iter()
                .enumerate()
            {
                let before = get_timer();
                let sequence = queue.push(kind);
                let after = get_timer();

                // When / Then
                let queued = kind == InputRequestKind::INPUT_REQUEST_QUEUE;
                assert_eq!(queue.expiry(index, before), (sequence, false, queued), "expired at creation");
                assert_eq!(
                    queue.expiry(index, after + 1),
                    (sequence, true, queued),
                    "not expired after creation"
                );
            }
            assert_eq!(queue.len(), kinds.len(), "expiry query removed a request");
            assert_eq!(queue.front_sequence(), Some(0), "expiry query reordered requests");
        }
    }

    mod ordering {
        use super::super::*;

        /// Given three requests, when the middle is removed, then the surviving IDs retain their order.
        #[test]
        fn removing_a_middle_request_keeps_the_front_and_last() {
            // Given
            let mut queue = ReplyQueue::default();
            let first = queue.push(InputRequestKind::INPUT_REQUEST_QUEUE);
            let middle = queue.push(InputRequestKind::INPUT_REQUEST_PALETTE);
            let last = queue.push(InputRequestKind::INPUT_REQUEST_QUEUE);
            // When
            queue.remove(middle);
            // Then
            assert_eq!(queue.len(), 2, "removal changed more than one request");
            assert_eq!(queue.front_sequence(), Some(first), "the front request moved");
            queue.remove(first);
            assert_eq!(queue.front_sequence(), Some(last), "the last request moved");
        }
    }

    mod capture {
        use super::super::*;
        use crate::emulator::test_support::input::ReplyCapture;

        /// Given a capture sink, when replies arrive in fragments, then take returns their bytes in order.
        #[test]
        fn taking_fragments_preserves_non_utf8_and_embedded_nul() {
            // Given
            let mut queue = ReplyQueue::default();
            queue.capture();
            // When
            assert!(queue.capture_reply(b"\x1b]"));
            assert!(queue.capture_reply(b"\xff\0\x07"));
            let bytes = queue.take_replies();
            // Then
            assert_eq!(bytes, b"\x1b]\xff\0\x07", "capture changed or reordered reply bytes");
            assert!(
                queue
                    .take_replies()
                    .is_empty(),
                "take sent the same reply twice"
            );
        }

        /// Given no capture sink, when bytes arrive, then the caller remains responsible for writing them.
        #[test]
        fn uncaptured_bytes_are_not_consumed() {
            // Given
            let mut queue = ReplyQueue::default();
            // When / Then
            assert!(!queue.capture_reply(b"reply"), "an uncaptured reply was consumed");
            assert!(
                queue
                    .take_replies()
                    .is_empty(),
                "an uncaptured reply was retained"
            );
        }
    }
}
