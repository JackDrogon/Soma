use std::num::NonZeroU64;

/// Nonzero identity of one mode instance on a pane, distinct from later modes on that same pane.
/// Retaining it does not keep the mode alive; holders check that the instance is still in the pane's mode stack.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[repr(transparent)]
pub struct ModeInstance(NonZeroU64);

impl ModeInstance {
    /// Validates an owner-supplied instance number; zero is not an instance.
    pub const fn new(value: u64) -> Option<Self> {
        match NonZeroU64::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }
}
