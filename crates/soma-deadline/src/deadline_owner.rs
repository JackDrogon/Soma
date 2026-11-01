use std::num::NonZeroU64;

use soma_kernel::model_key::{ClientKey, MonitorKey, PaneKey, RunShellKey, SessionKey, WindowKey};
use soma_runtime::identity::{IoEpoch, ResourceId};

/// Typed routing identity for a synchronous domain deadline, not an owning reference.
/// Domain owners must cancel their records on destruction; TTY epochs and UI instances
/// distinguish successive uses of an otherwise unchanged owner identity.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum DeadlineOwner {
    /// The server role itself, for maintenance, redraw and alert dispatch.
    Role,
    /// A client whose interaction, status or exit state owns the timer.
    Client(ClientKey),
    /// A session whose inactivity controls automatic locking.
    Session(SessionKey),
    /// A window whose rename, silence or viewport state owns the timer.
    Window(WindowKey),
    /// A pane whose resize, synchronized output or scrollbar state owns the timer.
    Pane(PaneKey),
    /// A registered parser whose incomplete sequences or requests may expire.
    Input(InputDeadlineOwner),
    /// One terminal resource incarnation, independent of later descriptor reuse.
    Tty {
        /// Runtime resource identity used to find the live terminal.
        resource: ResourceId,
        /// I/O generation that rejects deadlines from an earlier terminal incarnation.
        epoch: IoEpoch,
    },
    /// One mode instance on a pane, distinct from later modes on that same pane.
    UiMode {
        /// Pane whose mode stack is consulted at delivery time.
        pane: PaneKey,
        /// Instance identity that must still be present in that mode stack.
        instance: ModeInstance,
    },
    /// A registered subscription monitor awaiting its next scan.
    Monitor(MonitorKey),
    /// A run-shell operation awaiting delayed or repeated execution.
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
