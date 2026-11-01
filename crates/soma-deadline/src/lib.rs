//! Which domain owner a role timer belongs to and what it does when it fires. The runtime stores and orders the
//! records (`runtime::Deadlines<K>`); this context names the owners and kinds, like C's per-object `evtimer`s.

/// Domain operations selected when registered timers expire.
pub mod deadline_kind;
/// Non-owning identities used to route timers to live domain objects.
pub mod deadline_owner;
/// Role-local timer records and stable equal-deadline dispatch ordering.
pub mod deadline_state;
