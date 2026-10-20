//! Typed generational identities shared across contexts.
//! Encoding stores the slot in the low 32 bits and the generation in the high 32 bits.
//! These process-local keys are not user-visible IDs and do not act as keep-alive pins.

use std::num::NonZeroU64;

use crate::kernel::slots::GenerationalKey;

macro_rules! model_key {
    ($name:ident) => {
        /// Non-owning, process-local identity for an entry in its typed owner or layout store.
        /// Slot and generation are both nonzero; removing and reusing a slot changes
        /// its generation so stale keys cannot resolve. Not a user-visible tmux ID
        /// and not a keep-alive pin; only the issuing store may interpret this key.
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        #[repr(transparent)]
        pub struct $name(NonZeroU64);

        impl GenerationalKey for $name {
            /// Encodes an internal slot/generation pair, rejecting either zero component.
            fn from_parts(slot: u32, generation: u32) -> Option<Self> {
                if slot == 0 || generation == 0 {
                    return None;
                }
                Some(Self(NonZeroU64::new((u64::from(generation) << 32) | u64::from(slot))?))
            }

            fn slot(self) -> u32 {
                self.0.get() as u32
            }

            fn generation(self) -> u32 {
                (self.0.get() >> 32) as u32
            }
        }
    };
}

model_key!(SessionKey);
model_key!(SessionGroupKey);
model_key!(WindowKey);
model_key!(PaneKey);
model_key!(WinLinkKey);
model_key!(LayoutNodeKey);
model_key!(ClientKey);
model_key!(MonitorKey);
model_key!(HookMonitorKey);
model_key!(RunShellKey);
model_key!(IfShellKey);
model_key!(ClientFileKey);
model_key!(FormatJobKey);

/// One client keep-alive pin issued by the client registry and released explicitly by its owner.
#[must_use]
#[derive(Debug)]
pub struct ClientPin(ClientKey);

impl ClientPin {
    /// Wraps a client identity for a pin already retained by the issuing registry.
    pub fn new(client: ClientKey) -> Self {
        Self(client)
    }

    /// Reads the retained identity without transferring or duplicating ownership.
    pub fn client(&self) -> ClientKey {
        self.0
    }
}

/// Registry-local identity of a sink, independent of its allocation address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventSinkKey(u32);

impl EventSinkKey {
    /// Names the generation assigned by the owning event registry.
    pub const fn new(generation: u32) -> Self {
        Self(generation)
    }

    /// Returns the registration generation for interpretation by the owning event registry.
    pub const fn generation(self) -> u32 {
        self.0
    }
}

// Stores need copyable lookup identities; queue work owns the non-cloneable release keys.
model_key!(SourceFileId);
model_key!(CopyJobId);
model_key!(TreeContinuationId);

/// Once-only authority to consume or cancel a source-file continuation owner.
#[must_use]
#[derive(Debug)]
pub struct SourceFileKey(SourceFileId);

impl SourceFileKey {
    /// Wraps the registered owner identity for once-only source-file completion.
    pub fn new(id: SourceFileId) -> Self {
        Self(id)
    }

    /// Consumes completion authority and returns its registered owner identity.
    pub fn into_inner(self) -> SourceFileId {
        self.0
    }
}

/// Once-only authority to start or cancel a retained copy job.
#[must_use]
#[derive(Debug)]
pub struct CopyJobKey(CopyJobId);

impl CopyJobKey {
    /// Wraps the registered owner identity for once-only copy-job execution.
    pub fn new(id: CopyJobId) -> Self {
        Self(id)
    }

    /// Consumes execution authority and returns its registered owner identity.
    pub fn into_inner(self) -> CopyJobId {
        self.0
    }
}

/// Once-only authority to consume or cancel an exact tree-mode share.
#[must_use]
#[derive(Debug)]
pub struct TreeContinuationKey(TreeContinuationId);

impl TreeContinuationKey {
    /// Wraps the registered owner identity for once-only tree continuation.
    pub fn new(id: TreeContinuationId) -> Self {
        Self(id)
    }

    /// Consumes continuation authority and returns its registered owner identity.
    pub fn into_inner(self) -> TreeContinuationId {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use std::mem::size_of;

    use super::{
        ClientFileKey, ClientKey, FormatJobKey, IfShellKey, MonitorKey, PaneKey, RunShellKey, SessionKey,
        WinLinkKey, WindowKey,
    };

    #[test]
    fn model_keys_and_their_absence_fit_one_word() {
        assert_eq!(size_of::<SessionKey>(), size_of::<u64>());
        assert_eq!(size_of::<Option<SessionKey>>(), size_of::<u64>());
        assert_eq!(size_of::<Option<WindowKey>>(), size_of::<u64>());
        assert_eq!(size_of::<Option<PaneKey>>(), size_of::<u64>());
        assert_eq!(size_of::<Option<WinLinkKey>>(), size_of::<u64>());
        assert_eq!(size_of::<Option<ClientKey>>(), size_of::<u64>());
        assert_eq!(size_of::<Option<MonitorKey>>(), size_of::<u64>());
        assert_eq!(size_of::<Option<RunShellKey>>(), size_of::<u64>());
        assert_eq!(size_of::<Option<IfShellKey>>(), size_of::<u64>());
        assert_eq!(size_of::<Option<ClientFileKey>>(), size_of::<u64>());
        assert_eq!(size_of::<Option<FormatJobKey>>(), size_of::<u64>());
    }
}
