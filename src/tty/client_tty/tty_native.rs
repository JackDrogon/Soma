use crate::runtime::QuiesceIntent;

/// Terminal transport lifecycle mirrored alongside the role's resource table.
/// Quiescing waits for active-task retirement, then restoration, before suspend/close can complete.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TtyNativeLifecycle {
    #[default]
    Unregistered,
    Idle,
    Active,
    Quiescing {
        intent: QuiesceIntent,
        restore_started: bool,
    },
    Suspended,
    Closed,
}
