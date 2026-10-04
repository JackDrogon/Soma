use super::{InputRequest, InputRequestKind, VecDeque};

/// Requests and captured replies owned by one parser, in terminal-observable order.
#[derive(Default)]
pub(super) struct ReplyQueue {
    requests: VecDeque<(u64, InputRequest)>,
    next_sequence: u64,
    captured: Option<Vec<u8>>,
}

impl ReplyQueue {
    pub(super) fn is_empty(&self) -> bool {
        self.requests
            .is_empty()
    }

    pub(super) fn len(&self) -> usize {
        self.requests
            .len()
    }

    pub(super) fn front_sequence(&self) -> Option<u64> {
        self.requests
            .front()
            .map(|(sequence, _)| *sequence)
    }

    fn index(&self, sequence: u64) -> usize {
        self.requests
            .binary_search_by_key(&sequence, |(sequence, _)| *sequence)
            .expect("input request missing from owner")
    }

    pub(super) fn request(&self, sequence: u64) -> &InputRequest {
        &self.requests[self.index(sequence)].1
    }

    pub(super) fn request_mut(&mut self, sequence: u64) -> &mut InputRequest {
        let index = self.index(sequence);
        &mut self.requests[index].1
    }

    pub(super) fn remove(&mut self, sequence: u64) -> InputRequest {
        let index = self.index(sequence);
        self.requests
            .remove(index)
            .expect("input request missing from owner")
            .1
    }

    pub(super) fn push(&mut self, request_type: InputRequestKind) -> u64 {
        let request = InputRequest::new(request_type);
        let sequence = self.next_sequence;
        self.next_sequence += 1;
        self.requests
            .push_back((sequence, request));
        sequence
    }

    pub(super) fn expiry(&self, index: usize, expired_before: u64) -> (u64, bool, bool) {
        let (sequence, request) = &self.requests[index];
        (*sequence, request.is_expired(expired_before), request.is_queued())
    }

    pub(super) fn capture(&mut self) {
        self.captured = Some(Vec::new());
    }

    pub(super) fn capture_reply(&mut self, bytes: &[u8]) -> bool {
        let Some(captured) = &mut self.captured else {
            return false;
        };
        captured.extend_from_slice(bytes);
        true
    }

    pub(super) fn take_captured(&mut self) -> Vec<u8> {
        match &mut self.captured {
            Some(captured) => std::mem::take(captured),
            None => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    mod expiry {
        use super::super::*;
        use crate::app::tmux::get_timer;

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

        /// Given a capture sink, when replies arrive in fragments, then take returns their bytes in order.
        #[test]
        fn taking_fragments_preserves_non_utf8_and_embedded_nul() {
            // Given
            let mut queue = ReplyQueue::default();
            queue.capture();
            // When
            assert!(queue.capture_reply(b"\x1b]"));
            assert!(queue.capture_reply(b"\xff\0\x07"));
            let bytes = queue.take_captured();
            // Then
            assert_eq!(bytes, b"\x1b]\xff\0\x07", "capture changed or reordered reply bytes");
            assert!(
                queue
                    .take_captured()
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
                    .take_captured()
                    .is_empty(),
                "an uncaptured reply was retained"
            );
        }
    }
}
