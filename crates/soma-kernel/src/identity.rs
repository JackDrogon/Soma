use std::num::NonZeroU64;

/// Nonzero process-local job identity, independent of an OS process ID or resource slot.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct JobId(NonZeroU64);

impl JobId {
    /// Rejects the zero sentinel without registering or retaining a job.
    pub const fn new(value: u64) -> Option<Self> {
        match NonZeroU64::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }
}
