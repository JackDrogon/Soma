use bstr::BString;
use soma_deadline::deadline_owner::InputDeadlineOwner;
use soma_kernel::model_key::ClientKey;
use soma_platform::osdep_linux::get_timer;

use super::input_terminator::InputTerminator;

/// Terminal palette query, clipboard query or deferred-reply identity from tmux `input_request_type`.
/// Associated constants define the supported values; only queued replies own a reply payload.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct InputRequestKind(u32);

impl InputRequestKind {
    /// A palette query awaiting the selected outer terminal's colour answer.
    pub const INPUT_REQUEST_PALETTE: Self = Self(0);
    /// A clipboard query awaiting selection data from an outer terminal.
    pub const INPUT_REQUEST_CLIPBOARD: Self = Self(1);
    /// An owned reply withheld until earlier terminal queries have completed.
    pub const INPUT_REQUEST_QUEUE: Self = Self(2);
}

/// Stable identity for one request in a registered parser's queue.
/// The owner and monotonically assigned sequence must both match the parser being accessed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InputRequestId {
    owner: InputDeadlineOwner,
    sequence: u64,
}

impl InputRequestId {
    /// Identifies a request by its registered parser and parser-local sequence.
    pub(crate) fn new(owner: InputDeadlineOwner, sequence: u64) -> Self {
        Self {
            owner,
            sequence,
        }
    }

    /// Returns the registered parser that owns this request.
    pub(crate) fn owner(&self) -> InputDeadlineOwner {
        self.owner
    }

    /// Returns this request's parser-local sequence.
    pub(crate) fn sequence(&self) -> u64 {
        self.sequence
    }
}

/// One parser-owned terminal query or delayed reply, mirroring tmux `struct input_request`.
/// Client-linked queries hold registry identity, not the client; only queued replies own payload bytes.
pub(crate) struct InputRequest {
    client: Option<ClientKey>,
    request_type: InputRequestKind,
    created_at: u64,
    end: InputTerminator,
    index: i32,
    /// The complete reply an `INPUT_REQUEST_QUEUE` request holds back until the
    /// requests queued before it have been answered.
    ///
    /// Only that type owns a reply. A palette or clipboard request is answered
    /// from `input_request_reply`, whose data belongs to its caller, so it
    /// leaves this empty and nothing here can release the wrong payload.
    ///
    /// The owned bytes end at the first NUL, as `xvasprintf`'s result did.
    reply: Option<BString>,
}

impl InputRequest {
    /// Creates tmux `input_make_request()`'s initial request state, timestamped at construction.
    /// Client identity, selection index and any owned reply are filled by the dispatch path later.
    pub(crate) fn new(request_type: InputRequestKind) -> Self {
        Self {
            client: None,
            request_type,
            created_at: get_timer(),
            end: InputTerminator::INPUT_END_ST,
            index: 0,
            reply: None,
        }
    }

    /// Returns the client whose terminal is answering this request.
    pub(crate) fn client(&self) -> Option<ClientKey> {
        self.client
    }

    /// Links this request to the client selected for its terminal query.
    pub(crate) fn set_client(&mut self, client: Option<ClientKey>) {
        self.client = client;
    }

    /// Returns the terminal query or queued-reply kind.
    pub(crate) fn request_type(&self) -> InputRequestKind {
        self.request_type
    }

    /// Returns the string terminator retained for this request's reply.
    pub(crate) fn end(&self) -> InputTerminator {
        self.end
    }

    /// Retains the query's string terminator for its eventual reply.
    pub(crate) fn set_end(&mut self, end: InputTerminator) {
        self.end = end;
    }

    /// Returns the palette index or clipboard terminator encoded by the query.
    pub(crate) fn index(&self) -> i32 {
        self.index
    }

    /// Stores the palette index or clipboard terminator encoded by the query.
    pub(crate) fn set_index(&mut self, index: i32) {
        self.index = index;
    }

    /// Takes the queued reply so it cannot be sent twice.
    pub(crate) fn take_reply(&mut self) -> Option<BString> {
        self.reply
            .take()
    }

    /// Stores the complete reply held behind earlier requests.
    pub(crate) fn set_reply(&mut self, reply: Option<BString>) {
        self.reply = reply;
    }

    /// Uses the request timer's strict cutoff: equality remains live.
    pub(crate) fn is_expired(&self, expired_before: u64) -> bool {
        self.created_at < expired_before
    }

    /// Whether this request holds an ordered reply instead of awaiting an outer-terminal answer.
    pub(crate) fn is_queued(&self) -> bool {
        self.request_type == InputRequestKind::INPUT_REQUEST_QUEUE
    }
}

#[cfg(test)]
mod tests {
    use super::{InputRequest, InputRequestKind, InputTerminator};

    /// Given each string terminator, when a request is created, then replies keep ST and BEL bytes distinct.
    #[test]
    fn requests_default_to_st_and_terminators_keep_terminal_bytes() {
        assert_eq!(InputTerminator::INPUT_END_ST.terminator(), b"\x1B\\");
        assert_eq!(InputTerminator::INPUT_END_BEL.terminator(), b"\x07");
        for kind in [
            InputRequestKind::INPUT_REQUEST_PALETTE,
            InputRequestKind::INPUT_REQUEST_CLIPBOARD,
            InputRequestKind::INPUT_REQUEST_QUEUE,
        ] {
            let request = InputRequest::new(kind);
            assert!(request.request_type == kind);
            assert_eq!(
                request
                    .end
                    .terminator(),
                b"\x1B\\"
            );
            assert_eq!(request.is_queued(), kind == InputRequestKind::INPUT_REQUEST_QUEUE);
        }
    }

    /// Given each request kind at the cutoff, when expiry is queried, then the cutoff is strict and kind stays separate.
    #[test]
    fn cutoff_equality_is_not_expired_and_only_queue_requests_are_queued() {
        // Given
        let kinds = [
            InputRequestKind::INPUT_REQUEST_QUEUE,
            InputRequestKind::INPUT_REQUEST_PALETTE,
            InputRequestKind::INPUT_REQUEST_CLIPBOARD,
        ];
        for kind in kinds {
            let request = InputRequest::new(kind);
            let created_at = request.created_at;
            // When / Then
            let queued = kind == InputRequestKind::INPUT_REQUEST_QUEUE;
            assert!(!request.is_expired(created_at - 1), "before cutoff");
            assert!(!request.is_expired(created_at), "equal cutoff");
            assert!(request.is_expired(created_at + 1), "after cutoff");
            assert_eq!(request.is_queued(), queued, "request kind changed");
        }
    }
}
