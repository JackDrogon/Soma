use std::num::NonZeroU64;

use soma_kernel::model_key::FormatJobKey;

/// Nonzero, role-local serial for a queued format-job start; serials are not reused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(transparent)]
pub struct StartRequestId(NonZeroU64);

impl StartRequestId {
    /// Validates a raw request serial, rejecting zero without allocating or consuming an ID.
    pub(crate) const fn new(raw: u64) -> Option<Self> {
        match NonZeroU64::new(raw) {
            Some(raw) => Some(Self(raw)),
            None => None,
        }
    }

    /// Nonzero serial used to reject stale starts; it has no time or process-ID meaning.
    pub(crate) const fn get(self) -> u64 {
        self.0
            .get()
    }
}

/// A deferred format-job start paired with its request serial and non-owning registry key.
/// The job may disappear before the driver consumes the request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FormatStartRequest {
    /// Non-reused serial checked against the job's current request to reject stale starts.
    pub id: StartRequestId,
    /// Non-owning job identity revalidated when the driver consumes this request.
    pub job: FormatJobKey,
}
