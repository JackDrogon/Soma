use std::num::NonZeroU64;

use crate::kernel::model_key::{ClientKey, MonitorKey, PaneKey, RunShellKey, SessionKey, WindowKey};
use crate::runtime::identity::{IoEpoch, ResourceId};

/// Typed routing identity for a synchronous domain deadline, not an owning reference.
/// Domain owners must cancel their records on destruction; TTY epochs and UI instances
/// distinguish successive uses of an otherwise unchanged owner identity.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum DeadlineOwner {
    Role,
    Client(ClientKey),
    Session(SessionKey),
    Window(WindowKey),
    Pane(PaneKey),
    Input(InputDeadlineOwner),
    Tty {
        resource: ResourceId,
        epoch: IoEpoch,
    },
    UiMode {
        pane: PaneKey,
        instance: ModeInstance,
    },
    Monitor(MonitorKey),
    RunShell(RunShellKey),
}

/// Nonzero identity of an input parser that owns timeout state outside this table.
/// Retaining the identity does not keep the parser alive or cancel its deadlines.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(transparent)]
pub struct InputDeadlineOwner(NonZeroU64);

impl InputDeadlineOwner {
    /// Validate a parser-supplied identity, rejecting the zero sentinel.
    pub const fn new(value: u64) -> Option<Self> {
        match NonZeroU64::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }
}

macro_rules! deadline_owner_key {
    ($name:ident) => {
        /// Nonzero identity for a UI mode instance, carried by deadlines without owning the mode.
        /// Distinct instances let dispatch distinguish successive modes on the same pane.
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        #[repr(transparent)]
        pub struct $name(NonZeroU64);

        impl $name {
            /// Validate an owner-supplied instance identity; zero is not an instance.
            pub const fn new(value: u64) -> Option<Self> {
                match NonZeroU64::new(value) {
                    Some(value) => Some(Self(value)),
                    None => None,
                }
            }
        }
    };
}

deadline_owner_key!(ModeInstance);
