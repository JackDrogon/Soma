//! Which domain owner a role timer belongs to and what it does when it fires. The runtime stores and orders the
//! records (`runtime::Deadlines<K>`); this context names the owners and kinds, like C's per-object `evtimer`s.

mod deadline_kind;
mod deadline_owner;
mod deadline_state;

pub use deadline_kind::DeadlineKind;
pub use deadline_owner::{DeadlineOwner, InputDeadlineOwner, ModeInstance};
pub use deadline_state::DeadlineState;

/// The role's deadline table, keyed by domain owner and kind.
pub type Deadlines = crate::runtime::Deadlines<DeadlineKind>;
/// A due deadline popped from the role's table.
pub type DueDeadline = crate::runtime::DueDeadline<DeadlineKind>;
