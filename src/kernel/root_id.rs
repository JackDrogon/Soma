use std::num::NonZeroU64;

/// Identity of one role root, unique within the process. It names the root
/// that armed a deadline or owns a client; it never resolves to the root.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RootId(NonZeroU64);

impl RootId {
    /// Only the app bootstrap allocator mints root identities.
    pub const fn from_raw(raw: NonZeroU64) -> Self {
        Self(raw)
    }
}
