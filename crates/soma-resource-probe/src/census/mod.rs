//! Diagnostic samples of live task futures, stream entries, descriptor ownership, registrations and payload.
//! The app defines the required owner-family table; missing contributors remain explicit coverage gaps.

/// One sample of the native resources a role holds.
pub mod native_resource_snapshot;
/// The census that collects native resource samples by owner family.
pub mod resource_census;
